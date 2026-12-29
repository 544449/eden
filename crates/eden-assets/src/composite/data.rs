//! The composite data file: the **on-disk** format.
//!
//! The archive record with id `0x33EA` — file id **13290** in the retail
//! archive. It names every wearable piece's geometry and texture `.dat` ids,
//! and which pieces exist for each (race, profession, composite type).
//!
//! # The record is sparse on disk
//!
//! An item record on disk is **variable length**: a flags word whose low 11
//! bits are a *presence bitmask*, followed by one `u32` per set bit. Parsing
//! expands it to a fixed twelve words. About half the possible fields are
//! present, so the file cannot be read at a fixed stride.
//!
//! # The format
//!
//! ```text
//! u8  race_count
//! // race_count * 11 * 20 lists, in that nesting order:
//! repeat race_count:
//!   repeat 11:                 // CHAR_PROFESSIONS
//!     repeat 20:               // COMPOSITE_TYPES, the width of the component table
//!       u16 count
//!       u16 item_id[count]
//! // then, until fewer than 4 bytes remain:
//! repeat:
//!   u32 flags                  // bits 0..=10 are a presence mask; 11.. are flags
//!   u32 field[popcount(flags & 0x7FF)]   // in ascending bit order
//! ```
//!
//! Nothing is aligned: the item records begin at whatever byte the id lists
//! ended on, and their `u32`s are read through a byte cursor. A scan that only
//! looks at 4-byte-aligned offsets can see none of them.
//!
//! # What parsing derives
//!
//! * The id lists are **concatenated** into one pool; each list's `count`
//!   prefix is consumed, not stored.
//! * Per (race, profession, composite type) an offset and count into the pool;
//!   the offset is the running total of every preceding list's length.
//! * Each item record is **zero-filled** to twelve words and the *k*-th present
//!   value is **scattered** to word `ctz(bit) + 1`, so `0` means "absent".
//!
//! [`CompositeData::ids`] slices the pool by the running total computed while
//! parsing.
//!
//! # The five parser questions
//!
//!    no items. [`CompositeData::parse`] accepts it — an empty table is a fact
//!    about the file, not a malformed file.
//! 2. **Maximum allocation.** Bounded linearly by the input, with the
//!    constants stated. `race_count` is a single byte, so the race index is at
//!    most `255 * 880` bytes. Every id costs 2 input bytes and 2 output bytes.
//!    Every item record costs **at least 4 input bytes** and exactly 48 output
//!    bytes, so items are capped at `input.len() / 4` records and
//!    `12 * input.len()` bytes. That 12x is the only amplification in the
//!    format and it is why the count is *derived from consumed input* rather
//!    than read from a header field: there is no attacker-controlled record
//!    count to inflate.
//! 3. **Truncation.** Refused. Every read goes through [`eden_core::Cursor`],
//!    and a list or record that runs past the end is a hard error.
//! 4. **Unknown version.** There is no version field; `race_count` is the
//!    first byte. A file with more races than Eden expects is **not** an
//!    error — the count drives the loop. Flags bits above the presence mask are
//!    carried verbatim (see [`super::CompositeItem::flags`]); only bits
//!    `0..=10` are interpreted here.
//! 5. **Invalid offset.** The format has none. Every length is relative to the
//!    cursor's own position, so no record can name a position outside itself —
//!    the same property that makes `MapChunks` safe. The one derived offset,
//!    the id pool's, is computed by this parser from lengths it has already
//!    validated, never read from the file.
//!
//! [`CompositeData::parse`] refuses 1-3 trailing bytes after the last record
//! ([`DataError::TrailingBytes`]), following the precedent
//! `crate::map::container` set — Eden's asset loader has no reason to be
//! lenient. The retail file ends exactly on a record boundary, which the
//! fixture test in this module checks.

use std::cell::Cell;

use eden_core::{Cursor, CursorError};

use super::item::{CompositeItem, ITEM_WORDS};
use super::layout::{CHAR_PROFESSIONS, COMPOSITE_TYPES};

/// The composite data file's id.
pub const COMPOSITE_DATA_FILE_ID: u32 = 0x33EA;

/// Bits `0..=10` of an item record's flags word are the presence mask; the
/// rest are flags proper.
/// Eleven is not a coincidence: the expanded record is twelve words, one flags
/// word plus **eleven** fields.
pub const PRESENCE_MASK: u32 = 0x7FF;

/// A valid record's word 0 is strictly above this.
const ITEM_VALID_ABOVE: u32 = 0x037F_FFFF;
/// The type reported for no record.
const NO_ITEM_TYPE: u32 = 0x14;

/// Lists per race: one per (profession, composite type) pair.
const LISTS_PER_RACE: usize = CHAR_PROFESSIONS * COMPOSITE_TYPES;

/// Per profession id, the campaign it belongs to (0 core). The id-list lookup
/// is its only use: a chapter maps to a race as
/// `chapter ? chapter - 1 : 0`, so professions 0..=6 stay at race 0, 7 and 8
/// take race 1 and 9 and 10 race 2.
const PROFESSION_CHAPTER: [u8; CHAR_PROFESSIONS] = [0, 0, 0, 0, 0, 0, 0, 2, 2, 3, 3];

thread_local! {
    /// A test's made-up chapters ([`use_test_profession_chapters`]), this
    /// thread only.
    static TEST_PROFESSION_CHAPTER: Cell<Option<&'static [u8]>> = const { Cell::new(None) };
}

/// Profession `profession`'s chapter (`0` core, else its campaign): this
/// thread's test table, else the shipped one; `None` past the table.
#[must_use]
pub fn profession_chapter(profession: usize) -> Option<u8> {
    TEST_PROFESSION_CHAPTER
        .get()
        .unwrap_or(&PROFESSION_CHAPTER)
        .get(profession)
        .copied()
}

/// Makes made-up chapters this thread's: for tests (here and in other
/// crates). Not the real ones: professions 7 and 8 chapter 3 (race 2), 9 and
/// 10 chapter 2 (race 1), the rest core.
#[doc(hidden)]
pub fn use_test_profession_chapters() {
    static MADE_UP: [u8; CHAR_PROFESSIONS] = [0, 0, 0, 0, 0, 0, 0, 3, 3, 2, 2];
    TEST_PROFESSION_CHAPTER.set(Some(&MADE_UP));
}

/// Ways the composite data file can fail to parse.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DataError {
    /// A read ran past the end of the input.
    #[error(transparent)]
    Cursor(#[from] CursorError),

    /// The record stream ended with 1-3 bytes left over. Refused.
    #[error("{count} trailing bytes after the last item record")]
    TrailingBytes {
        /// How many bytes were left, always `1..=3`.
        count: usize,
    },
}

/// One race's index into the id pool: how many item ids exist for each
/// (profession, composite type), and where they start.
///
/// It is not stored in the file; parsing derives it while walking the lists.
#[derive(Clone, Debug)]
struct RaceIndex {
    /// `[profession][composite_type] -> (offset into the pool, length)`.
    spans: Vec<(u32, u16)>,
}

/// A parsed composite data file.
///
/// Owns its data: parsing concatenates the id lists into one pool and expands
/// each sparse record into a dense [`CompositeItem`], which is what every
/// consumer wants.
#[derive(Clone, Debug)]
pub struct CompositeData {
    races: Vec<RaceIndex>,
    ids: Vec<u16>,
    items: Vec<CompositeItem>,
}

impl CompositeData {
    /// Parses the whole file.
    ///
    /// # Errors
    ///
    /// [`DataError::Cursor`] on any truncated list or record;
    /// [`DataError::TrailingBytes`] if the record stream does not end on a
    /// record boundary. There is no other failure mode — every bit pattern of
    /// a complete record is accepted.
    pub fn parse(input: &[u8]) -> Result<Self, DataError> {
        let mut c = Cursor::new(input);
        let race_count = usize::from(c.u8()?);

        // Section 1: race_count * 11 * 20 count-prefixed u16 lists, appended
        // into one pool. Each id costs two bytes of input, so `ids` can never
        // exceed input.len() / 2 entries.
        let mut ids: Vec<u16> = Vec::new();
        let mut races = Vec::with_capacity(race_count);
        for _ in 0..race_count {
            let mut spans = Vec::with_capacity(LISTS_PER_RACE);
            for _ in 0..LISTS_PER_RACE {
                let count = c.u16_le()?;
                // Validate the whole run before growing the pool: this is the
                // one place a length from the file sizes an allocation.
                let bytes = c.take(usize::from(count).saturating_mul(2))?;
                let offset = u32::try_from(ids.len()).unwrap_or(u32::MAX);
                ids.extend(
                    bytes
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|w| u16::from_le_bytes(*w)),
                );
                spans.push((offset, count));
            }
            races.push(RaceIndex { spans });
        }

        // Section 2: variable-length item records until the input runs out.
        // Every record consumes at least four bytes, so this loop terminates
        // and `items` is bounded by input.len() / 4.
        let mut items = Vec::new();
        while c.remaining() >= 4 {
            let flags = c.u32_le()?;
            let mut words = [0u32; ITEM_WORDS];
            words[0] = flags;
            let mut mask = flags & PRESENCE_MASK;
            while mask != 0 {
                let bit = mask.isolate_lowest_one();
                let value = c.u32_le()?;
                // `bit` has exactly one bit set, in 0..=10, so the index is
                // 1..=11 and always in range.
                let index = (bit.trailing_zeros() as usize).wrapping_add(1);
                if let Some(slot) = words.get_mut(index) {
                    *slot = value;
                }
                mask ^= bit;
            }
            items.push(CompositeItem::from_words(words));
        }
        if !c.is_empty() {
            return Err(DataError::TrailingBytes {
                count: c.remaining(),
            });
        }

        Ok(Self { races, ids, items })
    }

    /// How many races the file declares. The first byte.
    #[must_use]
    pub fn race_count(&self) -> usize {
        self.races.len()
    }

    /// Every item record, indexed by item id.
    #[must_use]
    pub fn items(&self) -> &[CompositeItem] {
        &self.items
    }

    /// The item record with this id, or `None` past the end.
    ///
    /// `None` for id 0 and for `id >= item_count`. Id `0` is a real record in
    /// the file (all-zero in retail) that is never handed out.
    #[must_use]
    pub fn item(&self, id: u32) -> Option<&CompositeItem> {
        if id == 0 {
            return None;
        }
        self.items.get(usize::try_from(id).ok()?)
    }

    /// Whether `id` names a record (`0 < id < count`) whose word 0 is above
    /// `0x037fffff`. A summary piece is added only when this holds and skipped
    /// otherwise.
    #[must_use]
    pub fn validates(&self, id: u32) -> bool {
        self.item(id)
            .is_some_and(|item| item.flags > ITEM_VALID_ABOVE)
    }

    /// The record's word 0 `>> 22`, or `0x14` for id 0 or past the end.
    #[must_use]
    pub fn item_type(&self, id: u32) -> u32 {
        self.item(id)
            .map_or(NO_ITEM_TYPE, CompositeItem::composite_type)
    }

    /// The item ids **stored** for one (race, profession, composite type),
    /// served from the derived pool offset rather than from a stored one.
    ///
    /// This is the stored list only: when it is empty,
    /// [`CompositeData::ids_with_fallback`] reads another race and this does
    /// not. Both are public because both are wanted — the raw entry is what
    /// makes the id lists a partition of the item table (the retail fixture
    /// test below checks exactly that, and cannot with the fallback in the
    /// way).
    #[must_use]
    pub fn ids(&self, race: usize, profession: usize, composite_type: usize) -> &[u16] {
        let Some(index) = self.races.get(race) else {
            return &[];
        };
        if profession >= CHAR_PROFESSIONS || composite_type >= COMPOSITE_TYPES {
            return &[];
        }
        let Some(&(offset, count)) = index.spans.get(
            profession
                .wrapping_mul(COMPOSITE_TYPES)
                .wrapping_add(composite_type),
        ) else {
            return &[];
        };
        let start = offset as usize;
        let end = start.saturating_add(usize::from(count));
        self.ids.get(start..end).unwrap_or(&[])
    }

    /// the id-list lookup in full: the stored list, or — when it is
    /// empty — the list at the race implied by the profession's home campaign.
    ///
    /// The steps:
    ///
    /// 1. A race past the table is an empty list (no fallback here).
    /// 2. The count at (race, profession, type); non-zero: that list.
    /// 3. Zero: the race becomes the profession's chapter minus one (0 for no
    ///    chapter, 0 again if past the table) and the count is read there; still
    ///    zero: an empty list.
    /// 4. The list starts at the pool offset of the race in use.
    ///
    /// The offset is taken at the **rewritten** race, which is what makes this
    /// a redirection rather than a merge: a Tyrian-created Dervish gets
    /// Nightfall armour geometry, from nothing in its own summary. Skipping it
    /// does not degrade output, it produces none — see
    /// `PROFESSION_CHAPTER`.
    ///
    /// An out-of-range race returns nothing **without** falling back, and a
    /// fallback race past the table is clamped to 0. A profession above 10
    /// gives an empty slice, as [`CompositeData::ids`] does.
    #[must_use]
    pub fn ids_with_fallback(
        &self,
        race: usize,
        profession: usize,
        composite_type: usize,
    ) -> &[u16] {
        if race >= self.races.len() {
            return &[];
        }
        let direct = self.ids(race, profession, composite_type);
        if !direct.is_empty() {
            return direct;
        }
        if profession >= CHAR_PROFESSIONS {
            return &[];
        }
        let chapter = profession_chapter(profession).unwrap_or(0);
        let mut fallback = usize::from(chapter.saturating_sub(1));
        if fallback >= self.races.len() {
            fallback = 0;
        }
        self.ids(fallback, profession, composite_type)
    }

    /// Total ids across every list — the size of the id pool.
    #[must_use]
    pub fn id_count(&self) -> usize {
        self.ids.len()
    }
}

#[cfg(test)]
mod tests;
