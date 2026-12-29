//! Locating the geoset array inside a `0x0FA0` geometry chunk.
//!
//! [`super::Geosets`] walks an array; this walks the chunk to find where that
//! array begins. Between the material area and the first geoset record sit
//! **two optional sections**, each gated by a bit of the chunk header's `+0x08`
//! byte.
//!
//! ```text
//! 0x00  header, 0x54 bytes                        crate::material::GeometryHeader
//!       hdr[0x30] x 0x1C, hdr[0x50] x variable    crate::material (pre-material tables)
//!       layered materials, binary materials       crate::material::MaterialSection
//!  ->   if hdr[0x08] & 0x20: 8-byte prologue,      THIS MODULE ("the 0x2E table")
//!         then prologue[4] records of 0x2E + payload
//!  ->   if hdr[0x08] & 0x80: hdr[0x52] records     THIS MODULE ("the 0x30 table")
//!         of 0x30, then a two-part trailer
//!       hdr[0x44] geoset records of 0x24          super::Geosets
//!       ... four further sections, NOT parsed     (see "What still is not walked")
//! ```
//!
//! This module names the fields for their offsets. Each table is also written by
//! a section of the `0x0BB8` → `0x0FA0` expansion:

//!
//! | this module's name | section |
//! |---|---|
//! | `TABLE_2E` (`0x2E` stride) | cloth |
//! | `TABLE_30` (`hdr[0x52] × 0x30` + two-part trailer) | lightning |
//! | `hdr[0x4C]` | collision geosets (v1) |
//! | `hdr[0x31]` / `hdr[0x32]` | streaks |
//! | `hdr[0x48]` | visibility objects |
//! | `hdr[0x34]` | particle clouds |
//!
//! **The strides agree on both sides**: `hdr[0x52] × 0x30` plus a two-part
//! trailer is `a × 0x30` then `b × 0x18 + c × 0x10`, and `TABLE_2E`'s `0x2E` is
//! the cloth expansion's output record field for field.
//!
//! # What still is not walked
//!
//! Four sections follow the geoset array — `hdr[0x4C]`, the
//! `hdr[0x31]`/`hdr[0x32]` blocks of `0x10` and `0x54`, `hdr[0x48]` records of
//! `4`, and a final section keyed on `hdr[0x34]`.
//! They sit **after** the array, so they do not block it and
//! are not needed here.
//!
//! One consequence worth stating, because it is the strongest validation this
//! format offers and it is **not** available yet: the whole chunk walk must land
//! exactly on the chunk end. Reaching that check needs those four sections.
//! Until then the array's *start* is validated by the geoset walk succeeding for
//! exactly `hdr[0x44]` records with every per-record invariant holding — see
//! `tests/real_model_geometry.rs`, which is that check over the retail archive.
//!
//! When fewer than 8 bytes remain for the `0x2E` prologue, Eden returns
//! [`GeometryChunkError::Cursor`].

use eden_core::{Cursor, CursorError};

use crate::material::{MaterialError, MaterialSection};

use super::geoset::{GeosetError, Geosets};
use super::geoset_count;

/// `hdr[0x08]` bit selecting the `0x2E`-stride section.
pub const SECTION_FLAG_TABLE_2E: u8 = 0x20;

/// `hdr[0x08]` bit selecting the `0x30`-stride section.
pub const SECTION_FLAG_TABLE_30: u8 = 0x80;

/// Bytes of prologue before the `0x2E` table, carrying its `u32` count at
/// `+0x04`.
pub const TABLE_2E_PROLOGUE_LEN: usize = 8;

/// Fixed part of one `0x2E`-stride record, before the payload its own fields
/// size.
pub const TABLE_2E_STRIDE: usize = 0x2E;

/// Stride of one `0x30`-stride record.
pub const TABLE_30_STRIDE: usize = 0x30;

/// Chunk-header offset of the `0x30` table's `u16` record count.
///
/// **Not** the skeleton chunk's `+0x52`: there is
/// a `table[hdr+0x52]` of `0x10`-byte records, but that is chunk `0x0FA1`'s
/// own `0x58`-byte header. Two chunks carrying a count at the same offset is a
/// coincidence of layout, and treating them as one field would mislocate
/// everything after it.
pub const TABLE_30_COUNT_OFFSET: usize = 0x52;

/// Where the geoset array is, and what the walk passed through to get there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct GeosetArray<'a> {
    material_end: usize,
    offset: usize,
    count: u32,
    bytes: &'a [u8],
}

impl<'a> GeosetArray<'a> {
    /// Chunk offset at which the material area ended — the point
    /// [`crate::material::MaterialSection::consumed_bytes`] reports, and the
    /// start of the two optional sections.
    #[must_use]
    pub fn material_end(&self) -> usize {
        self.material_end
    }

    /// Chunk offset of the first geoset record.
    #[must_use]
    pub fn offset(&self) -> usize {
        self.offset
    }

    /// The geoset count from chunk header `+0x44`.
    #[must_use]
    pub fn count(&self) -> u32 {
        self.count
    }

    /// The chunk from [`GeosetArray::offset`] to its end.
    ///
    /// **Longer than the array**: four further sections follow it, and this
    /// module does not walk them. [`super::Geosets`] stops after
    /// [`GeosetArray::count`] records, so the surplus is ignored rather than
    /// mistaken for slack — and [`super::Geosets::consumed_bytes`] after a
    /// full walk is the array's true length.
    #[must_use]
    pub fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Walks the array.
    ///
    /// # Errors
    ///
    /// [`GeosetError::CountTooLarge`] if the header's count exceeds the cap —
    /// though [`locate_geoset_array`] has already checked it.
    pub fn geosets(&self) -> Result<Geosets<'a>, GeosetError> {
        Geosets::new(self.bytes, self.count)
    }
}

/// Walks a `0x0FA0` geometry chunk as far as its geoset array.
///
/// `chunk` is the whole payload of chunk `0x0000_0FA0`, starting at its
/// version word.
///
/// `texture_name_count` is the entry count of the model's **`0x0FA5` string
/// table**, which lives in a different chunk of the same file; it is passed
/// straight to [`crate::material::MaterialSection::parse`], which
/// bounds-checks the layered dialect's texture indices against it. **A wrong
/// value fails the material parse and therefore this walk** — the sections are
/// sequential, so nothing downstream can be located without everything
/// upstream being right. That is the format's property, not a coupling this
/// function invents.
///
/// # Errors
///
/// [`GeometryChunkError`]. Truncation anywhere is
/// [`GeometryChunkError::Cursor`]; nothing is recovered from and nothing
/// partial is returned.
pub fn locate_geoset_array(
    chunk: &[u8],
    texture_name_count: u32,
) -> Result<GeosetArray<'_>, GeometryChunkError> {
    let materials = MaterialSection::parse(chunk, texture_name_count)?;
    let material_end = materials.consumed_bytes;
    let flags = materials.header.section_flags;

    let base = Cursor::new(chunk);
    let mut cur = base.at(material_end)?;

    if flags & SECTION_FLAG_TABLE_2E != 0 {
        walk_table_2e(&mut cur)?;
    }
    if flags & SECTION_FLAG_TABLE_30 != 0 {
        let mut at_count = base.at(TABLE_30_COUNT_OFFSET)?;
        walk_table_30(&mut cur, at_count.u16_le()?)?;
    }

    // Position within `chunk`: `cur` was opened at `material_end`, and
    // `Cursor::at` rebases, so its position is relative to that.
    let offset = material_end
        .checked_add(cur.position())
        .ok_or(GeometryChunkError::SizeOverflow)?;
    let count = geoset_count(chunk)?;
    let bytes = chunk
        .get(offset..)
        .ok_or(GeometryChunkError::SizeOverflow)?;

    Ok(GeosetArray {
        material_end,
        offset,
        count,
        bytes,
    })
}

/// The `hdr[0x08] & 0x20` section: an 8-byte prologue whose `+0x04` is a `u32`
/// count, then that many `0x2E`-byte records each followed by a payload its
/// own fields size.
///
/// The count must be non-zero, `pos + 0x2E <= end` is checked per record before
/// advancing, and the walk stops after exactly `count` records.
pub(crate) fn walk_table_2e(cur: &mut Cursor<'_>) -> Result<(), GeometryChunkError> {
    let prologue = cur.take(TABLE_2E_PROLOGUE_LEN)?;
    let count = u32_at(prologue, 4)?;
    if count == 0 {
        return Err(GeometryChunkError::Table2eCountZero);
    }

    let count_usize = usize::try_from(count).map_err(|_| GeometryChunkError::SizeOverflow)?;
    // Refuse a count the window could not hold at the *fixed* part alone,
    // before the loop runs: each record is at least `TABLE_2E_STRIDE` bytes.
    let _ = cur.bounded_count(count_usize, TABLE_2E_STRIDE)?;

    for index in 0..count {
        let record = cur.take(TABLE_2E_STRIDE)?;
        let payload = table_2e_payload_len(record, index)?;
        let payload = usize::try_from(payload).map_err(|_| GeometryChunkError::SizeOverflow)?;
        cur.skip(payload)?;
    }
    Ok(())
}

/// The record's payload size rule. Every operand is a field of the record,
/// named for its offset.
///
/// ```text
/// d    = (f0c & 0x02) ? 0 : n14 - f28
/// v    = (f0c & 0x40) ? n14 : f1a
/// size = (f13 * 8 + 0xC) * n14
///      + ( (d + f1e * 2) * 9
///        + ( f22 + (f26 + f24) * 2 + f04 + v + f00 ) * 2
///        + f2a + f16 ) * 2
/// ```
///
/// Computed in `u64`; both the underflow (`f28 > n14`) and any overflow are
/// rejected by name — the bounds check that follows would catch a wrapped value
/// anyway, but as a truncation error naming the wrong cause.
pub(crate) fn table_2e_payload_len(record: &[u8], index: u32) -> Result<u64, GeometryChunkError> {
    let flags = u8_at(record, 0x0C)?;
    let n14 = u64::from(u16_at(record, 0x14)?);
    let f28 = u64::from(u16_at(record, 0x28)?);

    let d = if flags & 0x02 != 0 {
        0
    } else {
        n14.checked_sub(f28)
            .ok_or(GeometryChunkError::Table2eSpanUnderflow {
                index,
                minuend: u16_at(record, 0x14)?,
                subtrahend: u16_at(record, 0x28)?,
            })?
    };
    let v = if flags & 0x40 != 0 {
        n14
    } else {
        u64::from(u32_at(record, 0x1A)?)
    };

    let f00 = u64::from(u32_at(record, 0x00)?);
    let f04 = u64::from(u32_at(record, 0x04)?);
    let f13 = u64::from(u8_at(record, 0x13)?);
    let f16 = u64::from(u32_at(record, 0x16)?);
    let f1e = u64::from(u32_at(record, 0x1E)?);
    let f22 = u64::from(u16_at(record, 0x22)?);
    let f24 = u64::from(u16_at(record, 0x24)?);
    let f26 = u64::from(u16_at(record, 0x26)?);
    let f2a = u64::from(u32_at(record, 0x2A)?);

    let size = (|| {
        let per_record = f13.checked_mul(8)?.checked_add(0xC)?.checked_mul(n14)?;
        let inner = f26
            .checked_add(f24)?
            .checked_mul(2)?
            .checked_add(f22)?
            .checked_add(f04)?
            .checked_add(v)?
            .checked_add(f00)?;
        let tail = f1e
            .checked_mul(2)?
            .checked_add(d)?
            .checked_mul(9)?
            .checked_add(inner.checked_mul(2)?)?
            .checked_add(f2a)?
            .checked_add(f16)?;
        per_record.checked_add(tail.checked_mul(2)?)
    })();

    size.ok_or(GeometryChunkError::Table2eSizeOverflow { index })
}

/// The `hdr[0x08] & 0x80` section: `count` records of `0x30`, then a trailer
/// of `ΣA` records of `0x18` followed by `ΣB` records of `0x10`, where `ΣA`
/// and `ΣB` sum the `u32`s at each record's `+0x28` and `+0x2C`.
///
/// A zero `count` and a zero `ΣA` or `ΣB` are rejected rather than treated as
/// an empty section.
fn walk_table_30(cur: &mut Cursor<'_>, count: u16) -> Result<(), GeometryChunkError> {
    if count == 0 {
        return Err(GeometryChunkError::Table30CountZero);
    }
    let count = usize::from(count);
    let _ = cur.bounded_count(count, TABLE_30_STRIDE)?;
    let span = count
        .checked_mul(TABLE_30_STRIDE)
        .ok_or(GeometryChunkError::SizeOverflow)?;
    let records = cur.take(span)?;

    // `u64` accumulators: `count` is a `u16` and each term a `u32`, so the
    // sums cannot exceed 2^48 and a 32-bit wrap is unreachable.
    let mut sum_18 = 0u64;
    let mut sum_10 = 0u64;
    for i in 0..count {
        let at = i
            .checked_mul(TABLE_30_STRIDE)
            .ok_or(GeometryChunkError::SizeOverflow)?;
        let record = records
            .get(at..)
            .ok_or(GeometryChunkError::SizeOverflow)?
            .get(..TABLE_30_STRIDE)
            .ok_or(GeometryChunkError::SizeOverflow)?;
        sum_18 = sum_18
            .checked_add(u64::from(u32_at(record, 0x28)?))
            .ok_or(GeometryChunkError::SizeOverflow)?;
        sum_10 = sum_10
            .checked_add(u64::from(u32_at(record, 0x2C)?))
            .ok_or(GeometryChunkError::SizeOverflow)?;
    }

    if sum_18 == 0 || sum_10 == 0 {
        return Err(GeometryChunkError::Table30EmptySum { sum_18, sum_10 });
    }

    let trailer = sum_18
        .checked_mul(0x18)
        .and_then(|a| sum_10.checked_mul(0x10).and_then(|b| a.checked_add(b)))
        .ok_or(GeometryChunkError::SizeOverflow)?;
    let trailer = usize::try_from(trailer).map_err(|_| GeometryChunkError::SizeOverflow)?;
    cur.skip(trailer)?;
    Ok(())
}

/// `record[off]`, bounds-checked. The records are read scalar by scalar
/// because several fields are unaligned — `+0x16`, `+0x1A`, `+0x1E` and
/// `+0x2A` are all `u32`s at odd word boundaries.
fn u8_at(record: &[u8], off: usize) -> Result<u8, CursorError> {
    Cursor::new(record).at(off)?.u8()
}

/// `record[off]` as a little-endian `u16`.
fn u16_at(record: &[u8], off: usize) -> Result<u16, CursorError> {
    Cursor::new(record).at(off)?.u16_le()
}

/// `record[off]` as a little-endian `u32`.
fn u32_at(record: &[u8], off: usize) -> Result<u32, CursorError> {
    Cursor::new(record).at(off)?.u32_le()
}

/// Why walking a geometry chunk to its geoset array failed.
///
/// Every number a diagnostic needs is a **named field**. `Copy` and
/// allocation-free.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum GeometryChunkError {
    /// A read ran past the end of the chunk, or a count could not fit in the
    /// bytes remaining.
    #[error(transparent)]
    Cursor(#[from] CursorError),

    /// The header, the two pre-material tables, or either material dialect
    /// failed. The geoset array cannot be located without them: the format is
    /// a pure sequential walk.
    #[error(transparent)]
    Material(#[from] MaterialError),

    /// The geoset count at header `+0x44` was rejected.
    #[error(transparent)]
    Geoset(#[from] GeosetError),

    /// The `0x2E` table's prologue declared a zero count.
    #[error("the 0x2e-stride section declares no records")]
    Table2eCountZero,

    /// A `0x2E` record has `+0x28 > +0x14` with flags bit `0x02` clear.
    #[error("0x2e record {index}: +0x14 is {minuend} but +0x28 is {subtrahend}")]
    Table2eSpanUnderflow {
        /// Position in the `0x2E` table.
        index: u32,
        /// The record's `+0x14`.
        minuend: u16,
        /// The record's `+0x28`.
        subtrahend: u16,
    },

    /// A `0x2E` record's payload size overflowed `u64`.
    #[error("0x2e record {index}: payload size overflowed")]
    Table2eSizeOverflow {
        /// Position in the `0x2E` table.
        index: u32,
    },

    /// Header `+0x52` was zero while the `0x80` gate was set.
    #[error("the 0x30-stride section is selected but header +0x52 is zero")]
    Table30CountZero,

    /// The `0x30` table's two column sums were not both non-zero.
    #[error("the 0x30-stride section sums to {sum_18} and {sum_10}; both must be non-zero")]
    Table30EmptySum {
        /// Σ of each record's `+0x28`, sizing the `0x18`-byte trailer.
        sum_18: u64,
        /// Σ of each record's `+0x2C`, sizing the `0x10`-byte trailer.
        sum_10: u64,
    },

    /// A size or offset term overflowed on this target. Unreachable on a
    /// 64-bit host for any real chunk; it exists so the arithmetic has no
    /// wrapping path at all.
    #[error("a size term overflowed")]
    SizeOverflow,
}

#[cfg(test)]
mod tests;
