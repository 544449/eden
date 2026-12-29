//! Two `0x0BB9` tail sections — sequence
//! deformers (`0x4000`) and sounds (`0x0200`) — and the sound add, which turns
//! the second into the `0x0FA1` sound tables.
//!
//! See [`super`] for the distribution note.
//!
//! # The two sections
//!
//! | flag | source | `0x0FA1` | stamp |
//! |---|---|---|---|
//! | `0x4000` | `u32 n`, then `n` × `{u32, u32, u32, u32 k, k × u32}` | the records verbatim | `u16 @ +0x52 = n` |
//! | `0x0200` | `u32 w`, `u32 n2`, then `w & 0xFFFF` records, then `n2 × 12` | [`add_sounds`]' two tables | `u32 @ +0x40`, `u32 @ +0x44` |
//!
//! A sound record is **21** bytes when `w & 0x1_0000` is set and **20** when
//! it is clear; the sound parse widens the 20-byte form to 21 by turning its
//! byte at `+8` into a `u16`. Every later step reads the 21-byte form.
//!
//! # The parser questions
//!
//! - **Minimum valid input.** A deformer section needs `n >= 1`: the client
//!   returns failure for `n == 0`, which fails the whole `3001` block. A sound
//!   section's minimum is its eight header bytes.
//! - **Maximum allocation.** Bounded by the input: a widened sound record is
//!   21 bytes for 20 read, and [`add_sounds`] writes 22 bytes per 21 read.
//!   Every count is checked against the bytes remaining first.
//! - **Truncation.** A cursor error naming the offset.
//! - **Unknown version / invalid offset.** Neither exists in these sections.

use std::borrow::Cow;

use eden_core::Cursor;

use super::bloat::BloatError;
use super::merge::client_sort;

/// Bytes of a sound record in the form every step after the sound parse reads.
pub const SOUND_RECORD_LEN: usize = 0x15;

/// Bytes of a sound record on disk when the header's wide bit is clear.
pub const NARROW_SOUND_RECORD_LEN: usize = 0x14;

/// The header bit that says the records are already 21 bytes.
pub const SOUNDS_WIDE: u32 = 0x1_0000;

/// Bytes of one second-table sound record, copied verbatim.
pub const SOUND_EXTRA_LEN: usize = 0x0C;

/// The one sound whose sequence id need not name a sequence: the sound add
/// files it under index `0x1_0000` with time `0` instead of dropping it.
pub const ANY_SEQUENCE_SOUND: u32 = 0xD3BD_F2C9;

/// The index [`ANY_SEQUENCE_SOUND`] is filed under.
const ANY_SEQUENCE_INDEX: u32 = 0x1_0000;

/// Bytes of one expanded sequence record, the table [`add_sounds`] searches.
const SEQUENCE_LEN: usize = crate::model::SEQUENCE_RECORD_LEN;

/// The id's offset inside an expanded sequence record.
const SEQUENCE_ID_AT: usize = 1;

/// The sound parse: the record count is the header word's low 16 bits.
const SOUNDS_COUNT_MASK: u32 = 0xFFFF;

/// Bytes of a deformer record's fixed head (the sequence-deformer parse).
pub const DEFORMER_HEAD_LEN: usize = 0x10;

/// Where in that head the key count sits.
pub const DEFORMER_KEY_COUNT_AT: usize = 0x0C;

/// Bytes per deformer key.
pub const DEFORMER_KEY_LEN: usize = 4;

/// Bytes per record of the sound add's first table in the expanded chunk: a
/// `u32` sequence index (in the index run) and 18 payload bytes.
pub const PLACED_SOUND_LEN: usize = 0x16;

// A 21-byte sound record's fields (the sound parse's output, the sound add's input).

/// `+0x00`, `u32`: the time within the sequence.
const SOUND_TIME: usize = 0x00;
/// `+0x04`, `u32`: the sequence id the sound belongs to.
const SOUND_SEQUENCE: usize = 0x04;
/// `+0x08`, `u16`: added to the sequence's index (a variant); a `u8` in the
/// narrow on-disk form.
const SOUND_VARIANT: usize = 0x08;
/// `+0x0A`, `u8`: copied, widened to `u32`. Meaning unknown.
const SOUND_BYTE: usize = 0x0A;
/// `+0x0B`, `u32`: copied. Meaning unknown.
const SOUND_WORD: usize = 0x0B;
/// `+0x0F`, `+0x11`, `+0x13`, three `u16`s: copied. Meaning unknown.
const SOUND_HALVES: [usize; 3] = [0x0F, 0x11, 0x13];

/// The `0x4000` section: its records, borrowed, and how many there are.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DeformerSection<'a> {
    /// The record count, stamped at `+0x52` as a `u16`.
    pub count: u32,
    /// Every record back to back, without the leading count: exactly what the
    /// client appends to `0x0FA1`.
    pub records: &'a [u8],
}

/// Reads the `0x4000` section (the sequence-deformer parse).
///
/// # Errors
///
/// [`BloatError::EmptySection`] for `n == 0`, the client's failure return;
/// [`BloatError::Animation`] for a record that runs off the chunk.
pub fn read_deformers<'a>(cur: &mut Cursor<'a>) -> Result<DeformerSection<'a>, BloatError> {
    let count = cur.u32_le()?;
    if count == 0 {
        return Err(BloatError::EmptySection {
            flag: super::bloat::FLAG_SEQ_DEFORMERS,
        });
    }
    let start = cur.position();
    let n = usize::try_from(count).unwrap_or(usize::MAX);
    // A record is at least its head.
    let _ = cur.bounded_count(n, DEFORMER_HEAD_LEN)?;
    for _ in 0..n {
        let head = cur.take(DEFORMER_HEAD_LEN)?;
        let k = u32_at(head, DEFORMER_KEY_COUNT_AT);
        let k = cur.bounded_count(usize::try_from(k).unwrap_or(usize::MAX), DEFORMER_KEY_LEN)?;
        cur.skip(k.saturating_mul(DEFORMER_KEY_LEN))?;
    }
    let len = cur.position().saturating_sub(start);
    let records = cur.at(start)?.take(len)?;
    Ok(DeformerSection { count, records })
}

/// The `0x0200` section, with its records in the 21-byte form.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SoundSection<'a> {
    /// `w & 0xFFFF` records of [`SOUND_RECORD_LEN`] bytes: borrowed when the
    /// source was already wide, widened and owned when it was not.
    pub records: Cow<'a, [u8]>,
    /// `n2` records of [`SOUND_EXTRA_LEN`] bytes, verbatim.
    pub extra: &'a [u8],
}

impl SoundSection<'_> {
    /// How many 21-byte records there are: the sound parse's `+0x40` stamp.
    #[must_use]
    pub fn record_count(&self) -> usize {
        self.records.as_chunks::<SOUND_RECORD_LEN>().0.iter().len()
    }

    /// How many 12-byte records there are: the `+0x44` stamp.
    #[must_use]
    pub fn extra_count(&self) -> usize {
        self.extra.as_chunks::<SOUND_EXTRA_LEN>().0.iter().len()
    }
}

/// Reads the `0x0200` section (the sound parse).
///
/// # Errors
///
/// [`BloatError::Animation`] for a section that runs off the chunk.
pub fn read_sounds<'a>(cur: &mut Cursor<'a>) -> Result<SoundSection<'a>, BloatError> {
    let word = cur.u32_le()?;
    let extra_count = cur.u32_le()?;
    let n = usize::try_from(word & SOUNDS_COUNT_MASK).unwrap_or(usize::MAX);
    let wide = word & SOUNDS_WIDE != 0;
    let stride = if wide {
        SOUND_RECORD_LEN
    } else {
        NARROW_SOUND_RECORD_LEN
    };
    let n = cur.bounded_count(n, stride)?;
    let raw = cur.take(n.saturating_mul(stride))?;
    let m = cur.bounded_count(
        usize::try_from(extra_count).unwrap_or(usize::MAX),
        SOUND_EXTRA_LEN,
    )?;
    let extra = cur.take(m.saturating_mul(SOUND_EXTRA_LEN))?;
    let records = if wide {
        Cow::Borrowed(raw)
    } else {
        let mut out = Vec::with_capacity(n.saturating_mul(SOUND_RECORD_LEN));
        for r in raw.as_chunks::<NARROW_SOUND_RECORD_LEN>().0 {
            // `+0x00..+0x08` as is, the byte at `+8` widened to a `u16`, then
            // `+9 ..` shifted up by one.
            let (head, rest) = r.split_at(SOUND_VARIANT);
            let (widened, tail) = rest.split_first().unwrap_or((&0, &[]));
            out.extend_from_slice(head);
            out.extend_from_slice(&u16::from(*widened).to_le_bytes());
            out.extend_from_slice(tail);
        }
        Cow::Owned(out)
    };
    Ok(SoundSection { records, extra })
}

/// One the sound add record before it is split into the two output runs.
#[derive(Clone, Copy, Debug)]
struct Placed {
    sequence: u32,
    time: u32,
    byte: u32,
    word: u32,
    halves: [u16; 3],
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    at.checked_add(4)
        .and_then(|end| bytes.get(at..end))
        .and_then(|w| <[u8; 4]>::try_from(w).ok())
        .map_or(0, u32::from_le_bytes)
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    at.checked_add(2)
        .and_then(|end| bytes.get(at..end))
        .and_then(|w| <[u8; 2]>::try_from(w).ok())
        .map_or(0, u16::from_le_bytes)
}

/// The sequence id of expanded record `index`.
fn sequence_id(sequences: &[u8], index: usize) -> Option<u32> {
    let at = index
        .checked_mul(SEQUENCE_LEN)?
        .checked_add(SEQUENCE_ID_AT)?;
    sequences
        .get(at..)?
        .first_chunk::<4>()
        .map(|w| u32::from_le_bytes(*w))
}

/// The sound add's search: the client's own halving loop over the expanded
/// sequence table, which is a lower bound on a sorted table and is
/// reproduced exactly so an unsorted one (a model with no additional files
/// keeps its source order) lands where the client's does.
fn lower_bound(sequences: &[u8], count: usize, key: u32) -> usize {
    let mut hi = count;
    if count == 0 {
        return hi;
    }
    let mut lo = 0usize;
    loop {
        let span = hi.saturating_sub(lo);
        let mid = lo.saturating_add(span >> 1);
        if sequence_id(sequences, mid).is_some_and(|id| id < key) {
            lo = mid;
        } else {
            hi = mid;
        }
        if span < 2 {
            return hi;
        }
    }
}

/// What [`add_sounds`] did.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct SoundsReport {
    /// Records written to the first table (`+0x40`).
    pub placed: u32,
    /// Records whose sequence id named no sequence and were dropped, as the
    /// client does.
    pub missing: u32,
}

/// The sound add: files each 21-byte sound record under the index of the
/// sequence it names, sorts them, and appends the two sound tables.
///
/// `sequences` is the expanded sequence table (`count` records of 23 bytes)
/// in its final order. Output, appended to `out`: `u32 index[placed]`, then
/// `placed` × `{u32 time, u32 byte, u32 word, u16 × 3}`, then the section's
/// second table verbatim. The caller stamps `+0x40 = placed` and
/// `+0x44 = extra_count`.
pub fn add_sounds(
    sequences: &[u8],
    count: usize,
    sounds: Option<&SoundSection<'_>>,
    out: &mut Vec<u8>,
) -> SoundsReport {
    let mut report = SoundsReport::default();
    let Some(sounds) = sounds else {
        return report;
    };
    let mut placed: Vec<Placed> = Vec::with_capacity(sounds.record_count());
    for r in sounds.records.as_chunks::<SOUND_RECORD_LEN>().0 {
        let key = u32_at(r, SOUND_SEQUENCE);
        let variant = usize::from(u16_at(r, SOUND_VARIANT));
        let index = lower_bound(sequences, count, key).saturating_add(variant);
        let (sequence, time) = if index < count && sequence_id(sequences, index) == Some(key) {
            (
                u32::try_from(index).unwrap_or(u32::MAX),
                u32_at(r, SOUND_TIME),
            )
        } else if key == ANY_SEQUENCE_SOUND {
            (ANY_SEQUENCE_INDEX, 0)
        } else {
            report.missing = report.missing.saturating_add(1);
            continue;
        };
        placed.push(Placed {
            sequence,
            time,
            byte: u32::from(r.get(SOUND_BYTE).copied().unwrap_or(0)),
            word: u32_at(r, SOUND_WORD),
            halves: SOUND_HALVES.map(|at| u16_at(r, at)),
        });
    }
    // The client sorts only from two records up; its sort of one is a no-op
    // anyway. `time` compares SIGNED, as the client's does.
    client_sort(&mut placed, |a, b| {
        (a.sequence, a.time.cast_signed()) < (b.sequence, b.time.cast_signed())
    });
    for p in &placed {
        out.extend_from_slice(&p.sequence.to_le_bytes());
    }
    for p in &placed {
        out.extend_from_slice(&p.time.to_le_bytes());
        out.extend_from_slice(&p.byte.to_le_bytes());
        out.extend_from_slice(&p.word.to_le_bytes());
        for h in p.halves {
            out.extend_from_slice(&h.to_le_bytes());
        }
    }
    out.extend_from_slice(sounds.extra);
    report.placed = u32::try_from(placed.len()).unwrap_or(u32::MAX);
    report
}

#[cfg(test)]
mod tests;
