//! The index: a sorted array of fixed-stride entries, plus its snapshot file.
//!
//! 150k entries x 32 bytes = **4.8 MB**, sorted by [`AssetId`], read fully
//! into memory at open. A `Vec` plus `binary_search_by_key` is cache-friendlier
//! than a tree, a hash file or an mmap at this size, and it is fifty lines.
//!
//! # The 32-byte stride, and the two reserved bytes
//!
//! **The stride is the one thing that cannot change without a format
//! restructure**, because the binary search is defined on it. The entry also
//! holds two zero `_reserved` bytes, *validated and not merely ignored*.
//!
//! **[`AssetId`] is an opaque `u64`** (not a location, not a legacy file id,
//! nothing inferable from its value). The fields are `id(8) + segment(4) +
//! offset(8) + stored_len(4) + plain_len(4)`, and `flags` is a `u16`, which
//! leaves room for the two reserved bytes. `flags` holds a codec (2 bits) and a
//! tombstone (1 bit).
//!
//! There are two flag words in the format: this one, with 13 spare bits, and the
//! **record header's `u8`**, with 7. The format makes the heap self-describing
//! so a lost index is rebuildable by linear scan, and that property holds only
//! because every bit here has a counterpart in the record header. **So 7 is the
//! binding budget, not 13.** A new flag is classified when it is allocated: a
//! *payload* property goes in both words; a *binding* property a scan may
//! re-derive or default may be index-only, and the allocation must say which it
//! is and why. A payload flag written only here breaks the rebuild guarantee
//! **silently** — invisible until someone actually rebuilds an index.
//!
//! # Layout, little-endian
//!
//! | Offset | Size | Field |
//! |---|---|---|
//! | `0x00` | 8 | `id` |
//! | `0x08` | 4 | `segment` |
//! | `0x0c` | 4 | `stored_len` |
//! | `0x10` | 8 | `offset` — [`ContainerOffset`], **`u64`, not negotiable** |
//! | `0x18` | 4 | `plain_len` |
//! | `0x1c` | 2 | `flags` — bits 0..1 codec, bit 2 tombstone |
//! | `0x1e` | 2 | `_reserved`, written zero, **validated** |
//!
//! `offset` is `u64`, *including* segment-relative offsets
//! that would fit in `u32` at a 1 GiB segment size — because segment size is a
//! tuning parameter, and a `u32` there would make a performance knob into a
//! correctness cliff. The retail dataset is at **97.9%** of the 32-bit ceiling.
//!
//! # The five parser questions
//!
//! 1. **Minimum valid input:** a 32-byte snapshot header declaring zero
//!    entries.
//! 2. **Maximum allocation:** `entry_count * 32` bytes, and `entry_count` is
//!    validated with [`eden_core::Cursor::bounded_count`] against the bytes
//!    actually present before a `Vec` is sized. A file claiming four billion
//!    entries allocates nothing.
//! 3. **Truncation:** [`eden_core::CursorErrorKind::Truncated`]; the whole
//!    snapshot is refused, never partially applied.
//! 4. **Unknown version:** refused at the superblock, before any index byte is
//!    read. The snapshot header repeats the version and
//!    refuses a mismatch anyway, because a `.idx` from another container is
//!    the case the superblock cannot see.
//! 5. **Invalid offset:** an entry's `offset`/`segment` are checked against
//!    the real segment file length by the reader, not here — this parser has
//!    no file to check against and must not pretend otherwise.

use crate::error::FormatError;
use crate::format::codec::Codec;
use crate::format::{FORMAT_VERSION, Writer, hash64};
use crate::offset::ContainerOffset;
use eden_core::{AssetId, Cursor};

/// Bytes one index entry occupies. **Frozen** — the binary search is defined
/// on this stride.
pub const INDEX_ENTRY_BYTES: usize = 32;

/// Bytes the snapshot file's header occupies.
pub const INDEX_HEADER_BYTES: usize = 32;

/// `"EDENIDX\0"`.
pub const INDEX_MAGIC: [u8; 8] = *b"EDENIDX\0";

/// Bits 0..1 of an entry's `flags`: the codec discriminant.
const FLAG_CODEC_MASK: u16 = 0b11;
/// Bit 2 of an entry's `flags`: the record is superseded.
pub const ENTRY_FLAG_TOMBSTONE: u16 = 1 << 2;

/// Where one asset's bytes are, and what they are.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct IndexEntry {
    /// The asset this binds.
    pub id: AssetId,
    /// Which segment file holds it.
    pub segment: u32,
    /// Byte offset of the **record header** within that segment.
    pub offset: ContainerOffset,
    /// Bytes on disk.
    pub stored_len: u32,
    /// Bytes after decompression; the allocation bound.
    pub plain_len: u32,
    /// How the payload is stored.
    pub codec: Codec,
    /// Whether this binding has been superseded.
    pub tombstone: bool,
}

impl IndexEntry {
    /// Serialises to exactly [`INDEX_ENTRY_BYTES`] bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; INDEX_ENTRY_BYTES] {
        let mut out = [0u8; INDEX_ENTRY_BYTES];
        let mut w = Writer::new(&mut out);
        w.u64(self.id.raw());
        w.u32(self.segment);
        w.u32(self.stored_len);
        w.u64(self.offset.get());
        w.u32(self.plain_len);
        w.u16(self.flag_bits());
        w.u16(0); // _reserved: written zero, validated on read
        out
    }

    fn flag_bits(&self) -> u16 {
        let codec = u16::from(self.codec.to_u8()) & FLAG_CODEC_MASK;
        if self.tombstone {
            codec | ENTRY_FLAG_TOMBSTONE
        } else {
            codec
        }
    }

    /// Parses one entry from the front of `cursor`.
    ///
    /// `index` is the entry's position in the array, carried only so
    /// [`FormatError::ReservedBytesNotZero`] can name the offending row.
    ///
    /// # Errors
    ///
    /// - [`FormatError::Cursor`] on truncation.
    /// - [`FormatError::UnknownCodec`] for a codec outside the closed codec set.
    /// - [`FormatError::ReservedBytesNotZero`] if `_reserved` is populated.
    pub fn parse(cursor: &mut Cursor<'_>, index: u32) -> Result<Self, FormatError> {
        let id = AssetId::from_raw(cursor.u64_le()?);
        let segment = cursor.u32_le()?;
        let stored_len = cursor.u32_le()?;
        let offset = ContainerOffset::new(cursor.u64_le()?);
        let plain_len = cursor.u32_le()?;
        let flags = cursor.u16_le()?;
        let reserved = cursor.u16_le()?;
        if reserved != 0 {
            return Err(FormatError::ReservedBytesNotZero {
                index,
                reserved: reserved.to_le_bytes(),
            });
        }
        let codec_bits = flags & FLAG_CODEC_MASK;
        // `codec_bits` is two bits, so this narrowing is exact; it is written
        // `try_from` rather than `as` because the 4 GiB ceiling's whole subject is what a
        // silent narrowing costs.
        let codec = Codec::from_u8(u8::try_from(codec_bits).unwrap_or(u8::MAX))?;
        Ok(Self {
            id,
            segment,
            offset,
            stored_len,
            plain_len,
            codec,
            tombstone: flags & ENTRY_FLAG_TOMBSTONE != 0,
        })
    }
}

/// One immutable index generation, in memory.
///
/// Readers clone an `Arc` of this and binary-search it; a reader holding an
/// older snapshot while the writer publishes keeps a consistent, slightly
/// stale view (MVCC obtained by refcounting rather than by design
/// effort).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct IndexSnapshot {
    generation: u64,
    entries: Vec<IndexEntry>,
}

impl IndexSnapshot {
    /// Builds a snapshot from entries already sorted and deduplicated.
    ///
    /// # Errors
    ///
    /// [`FormatError::IndexNotSorted`] if `entries` is not strictly ascending
    /// by [`AssetId`]. The binary search is defined on that order, so an
    /// unsorted index does not fail loudly — it returns the wrong asset.
    pub fn new(generation: u64, entries: Vec<IndexEntry>) -> Result<Self, FormatError> {
        for (i, pair) in entries.windows(2).enumerate() {
            let [a, b] = pair else { continue };
            if a.id >= b.id {
                return Err(FormatError::IndexNotSorted {
                    index: u32::try_from(i).unwrap_or(u32::MAX),
                });
            }
        }
        Ok(Self {
            generation,
            entries,
        })
    }

    /// Which generation this snapshot is.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Every entry, ascending by id. Tombstones included — a caller deciding
    /// whether an id is *live* must check [`IndexEntry::tombstone`], and
    /// [`Self::lookup`] does.
    #[must_use]
    pub fn entries(&self) -> &[IndexEntry] {
        &self.entries
    }

    /// The live entry binding `id`, if any.
    #[must_use]
    pub fn lookup(&self, id: AssetId) -> Option<&IndexEntry> {
        let at = self.entries.binary_search_by_key(&id, |e| e.id).ok()?;
        self.entries.get(at).filter(|e| !e.tombstone)
    }

    /// Applies one delta record, superseding any existing binding for its id.
    ///
    /// Keeps the array sorted, which is what makes the next reader's binary
    /// search correct without a re-sort at open.
    pub fn apply(&mut self, entry: IndexEntry) {
        match self.entries.binary_search_by_key(&entry.id, |e| e.id) {
            Ok(at) => {
                if let Some(slot) = self.entries.get_mut(at) {
                    *slot = entry;
                }
            }
            Err(at) => self.entries.insert(at, entry),
        }
    }

    /// Applies a batch of delta records in their order: **the same array as
    /// [`IndexSnapshot::apply`] on each in turn**, the last record for an id
    /// winning, in O(n + k log k) instead of one tail memmove per new id.
    ///
    /// Why it exists: a log replays in archive-offset order, not id order, so
    /// per-record `apply` inserts mid-array almost every time. A real
    /// container (an empty snapshot and a ~170k-entry log) moved
    /// ~2.3×10¹¹ bytes per open that way.
    pub fn apply_all(&mut self, entries: impl IntoIterator<Item = IndexEntry>) {
        let mut batch: Vec<IndexEntry> = entries.into_iter().collect();
        if batch.is_empty() {
            return;
        }
        // Stable: records for one id keep their log order, so the last of a
        // run is the newest.
        batch.sort_by_key(|e| e.id);
        let mut newest: Vec<IndexEntry> = Vec::with_capacity(batch.len());
        for entry in batch {
            match newest.last_mut() {
                Some(last) if last.id == entry.id => *last = entry,
                _ => newest.push(entry),
            }
        }
        // One merge of two id-sorted, id-unique runs; a batch record replaces
        // the snapshot's binding for its id.
        let old = std::mem::take(&mut self.entries);
        let mut merged = Vec::with_capacity(old.len().saturating_add(newest.len()));
        let mut old = old.into_iter().peekable();
        for entry in newest {
            while let Some(kept) = old.next_if(|kept| kept.id < entry.id) {
                merged.push(kept);
            }
            let _superseded = old.next_if(|kept| kept.id == entry.id);
            merged.push(entry);
        }
        merged.extend(old);
        self.entries = merged;
    }

    /// Sets the generation this snapshot represents.
    pub fn set_generation(&mut self, generation: u64) {
        self.generation = generation;
    }

    /// Serialises to a complete `.idx` file body.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut body = Vec::with_capacity(
            self.entries
                .len()
                .saturating_mul(INDEX_ENTRY_BYTES)
                .saturating_add(INDEX_HEADER_BYTES),
        );
        for entry in &self.entries {
            body.extend_from_slice(&entry.to_bytes());
        }
        let checksum = hash64(&body);

        let mut header = [0u8; INDEX_HEADER_BYTES];
        let mut w = Writer::new(&mut header);
        w.bytes(&INDEX_MAGIC);
        w.u32(FORMAT_VERSION);
        w.u32(u32::try_from(self.entries.len()).unwrap_or(u32::MAX));
        w.u64(self.generation);
        w.u64(checksum);

        let mut out = Vec::with_capacity(body.len().saturating_add(INDEX_HEADER_BYTES));
        out.extend_from_slice(&header);
        out.append(&mut body);
        out
    }

    /// Parses a complete `.idx` file.
    ///
    /// The whole snapshot is refused on any fault; there is no partial load.
    ///
    /// # Errors
    ///
    /// - [`FormatError::BadMagic`] / [`FormatError::UnsupportedVersion`].
    /// - [`FormatError::Cursor`] on truncation, including an `entry_count`
    ///   that does not fit the bytes present — checked with
    ///   [`eden_core::Cursor::bounded_count`] **before** anything is
    ///   allocated.
    /// - [`FormatError::ChecksumMismatch`] if the entry array's XXH3-64
    ///   disagrees.
    /// - [`FormatError::ReservedBytesNotZero`] / [`FormatError::UnknownCodec`]
    ///   / [`FormatError::IndexNotSorted`] from the entries.
    pub fn parse(bytes: &[u8]) -> Result<Self, FormatError> {
        let mut cursor = Cursor::new(bytes);
        let magic = cursor.array::<8>()?;
        if magic != INDEX_MAGIC {
            return Err(FormatError::BadMagic {
                structure: "index",
                expected: INDEX_MAGIC,
                found: magic,
            });
        }
        let version = cursor.u32_le()?;
        if version != FORMAT_VERSION {
            return Err(FormatError::UnsupportedVersion {
                found: version,
                supported: FORMAT_VERSION,
            });
        }
        let declared = cursor.u32_le()?;
        let generation = cursor.u64_le()?;
        let stored_checksum = cursor.u64_le()?;

        let count = cursor.bounded_count(
            usize::try_from(declared).unwrap_or(usize::MAX),
            INDEX_ENTRY_BYTES,
        )?;
        let body_len = count.saturating_mul(INDEX_ENTRY_BYTES);
        let body = cursor.take(body_len)?;
        let computed = hash64(body);
        if computed != stored_checksum {
            return Err(FormatError::ChecksumMismatch {
                structure: "index",
                stored: stored_checksum,
                computed,
            });
        }

        let mut entries = Vec::with_capacity(count);
        let mut body_cursor = Cursor::new(body);
        for i in 0..count {
            entries.push(IndexEntry::parse(
                &mut body_cursor,
                u32::try_from(i).unwrap_or(u32::MAX),
            )?);
        }
        Self::new(generation, entries)
    }
}

#[cfg(test)]
mod tests {
    use super::{INDEX_ENTRY_BYTES, IndexEntry, IndexSnapshot};
    use crate::error::FormatError;
    use crate::format::codec::Codec;
    use crate::offset::ContainerOffset;
    use eden_core::{AssetId, Cursor};

    fn entry(id: u64, offset: u64) -> IndexEntry {
        IndexEntry {
            id: AssetId::from_raw(id),
            segment: 1,
            offset: ContainerOffset::new(offset),
            stored_len: 100,
            plain_len: 200,
            codec: Codec::Lz4Block,
            tombstone: false,
        }
    }

    /// **`apply_all` builds exactly the array sequential `apply` builds**:
    /// last record per id wins, ids already in the snapshot are replaced, new
    /// ids are inserted in order. Fixture: an unsorted batch (archive-offset
    /// order, as a real log replays) with an id repeated three times, an id
    /// the snapshot already binds, a tombstone, and ids below, between and
    /// above the snapshot's. Fails when the FIRST record per id is kept, on id
    /// 7 and id 20.
    #[test]
    fn apply_all_matches_sequential_apply() {
        let mut base = IndexSnapshot::new(3, vec![entry(10, 1), entry(20, 2), entry(30, 3)])
            .expect("a sorted snapshot");
        let mut dead = entry(30, 99);
        dead.tombstone = true;
        let batch = [
            entry(7, 10),
            entry(25, 11),
            entry(20, 12),
            entry(7, 13),
            entry(40, 14),
            dead,
            entry(7, 15),
            entry(1, 16),
        ];
        let mut one_by_one = base.clone();
        for e in batch {
            one_by_one.apply(e);
        }
        base.apply_all(batch);
        assert_eq!(base.entries(), one_by_one.entries());
        assert_eq!(
            base.lookup(AssetId::from_raw(7)).map(|e| e.offset),
            Some(ContainerOffset::new(15))
        );
        assert_eq!(
            base.lookup(AssetId::from_raw(20)).map(|e| e.offset),
            Some(ContainerOffset::new(12))
        );
        assert!(
            base.lookup(AssetId::from_raw(30)).is_none(),
            "the tombstone replaced the binding"
        );
        let mut empty = base.clone();
        empty.apply_all([]);
        assert_eq!(
            empty.entries(),
            base.entries(),
            "an empty batch changes nothing"
        );
    }

    #[test]
    fn entry_stride_is_thirty_two() {
        // Frozen: the binary search is defined on it.
        assert_eq!(INDEX_ENTRY_BYTES, 32);
        assert_eq!(entry(1, 0).to_bytes().len(), 32);
    }

    #[test]
    fn entry_round_trips_an_offset_past_four_gibibytes() {
        // The 4 GiB ceiling's actual subject. If `offset` were serialised as u32 this
        // asserts a wrapped value and fails.
        let e = entry(1, 0x1_0000_0abc);
        let bytes = e.to_bytes();
        let mut cursor = Cursor::new(&bytes);
        let back = IndexEntry::parse(&mut cursor, 0).expect("parse");
        assert_eq!(back, e);
        assert_eq!(back.offset.get(), 0x1_0000_0abc);
    }

    #[test]
    fn entry_tombstone_and_codec_survive_the_flag_packing() {
        let mut e = entry(1, 0);
        e.tombstone = true;
        e.codec = Codec::None;
        let bytes = e.to_bytes();
        let mut cursor = Cursor::new(&bytes);
        assert_eq!(IndexEntry::parse(&mut cursor, 0).expect("parse"), e);
    }

    #[test]
    fn non_zero_reserved_bytes_are_rejected_and_name_the_row() {
        let mut bytes = entry(1, 0).to_bytes();
        let (_, tail) = bytes.split_at_mut(30);
        tail.copy_from_slice(&[0x01, 0x00]);
        let mut cursor = Cursor::new(&bytes);
        assert_eq!(
            IndexEntry::parse(&mut cursor, 17),
            Err(FormatError::ReservedBytesNotZero {
                index: 17,
                reserved: [0x01, 0x00],
            })
        );
    }

    #[test]
    fn snapshot_round_trips() {
        let snap =
            IndexSnapshot::new(7, vec![entry(1, 0), entry(2, 64), entry(9, 128)]).expect("sorted");
        let bytes = snap.to_bytes();
        assert_eq!(IndexSnapshot::parse(&bytes).expect("parse"), snap);
    }

    #[test]
    fn an_empty_snapshot_is_valid() {
        let snap = IndexSnapshot::new(0, Vec::new()).expect("empty is sorted");
        let bytes = snap.to_bytes();
        assert_eq!(bytes.len(), 32, "header only");
        assert_eq!(IndexSnapshot::parse(&bytes).expect("parse"), snap);
    }

    #[test]
    fn an_unsorted_snapshot_is_refused_rather_than_returning_wrong_assets() {
        let err = IndexSnapshot::new(0, vec![entry(2, 0), entry(1, 64)]).unwrap_err();
        assert_eq!(err, FormatError::IndexNotSorted { index: 0 });
    }

    #[test]
    fn a_duplicate_id_is_refused() {
        let err = IndexSnapshot::new(0, vec![entry(1, 0), entry(1, 64)]).unwrap_err();
        assert_eq!(err, FormatError::IndexNotSorted { index: 0 });
    }

    #[test]
    fn a_flipped_bit_in_the_entry_array_fails_the_checksum() {
        let snap = IndexSnapshot::new(1, vec![entry(1, 0), entry(2, 64)]).expect("sorted");
        let mut bytes = snap.to_bytes();
        let (_, body) = bytes.split_at_mut(32);
        let (first, _) = body.split_at_mut(1);
        first.copy_from_slice(&[0xFF]);
        assert!(matches!(
            IndexSnapshot::parse(&bytes),
            Err(FormatError::ChecksumMismatch { .. })
        ));
    }

    #[test]
    fn a_lying_entry_count_allocates_nothing() {
        // The whole point of `bounded_count`: a header claiming four billion
        // entries over a 32-byte body must fail, not reserve 128 GB.
        let snap = IndexSnapshot::new(1, Vec::new()).expect("empty");
        let mut bytes = snap.to_bytes();
        let (_, rest) = bytes.split_at_mut(12);
        let (count, _) = rest.split_at_mut(4);
        count.copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(
            IndexSnapshot::parse(&bytes),
            Err(FormatError::Cursor(_))
        ));
    }

    #[test]
    fn truncation_at_every_length_is_refused() {
        let snap = IndexSnapshot::new(3, vec![entry(1, 0), entry(5, 64)]).expect("sorted");
        let bytes = snap.to_bytes();
        for len in 0..bytes.len() {
            let (head, _) = bytes.split_at(len);
            assert!(
                IndexSnapshot::parse(head).is_err(),
                "a {len}-byte snapshot must not parse"
            );
        }
    }

    #[test]
    fn lookup_finds_live_entries_and_skips_tombstones() {
        let mut tomb = entry(5, 64);
        tomb.tombstone = true;
        let snap = IndexSnapshot::new(1, vec![entry(1, 0), tomb]).expect("sorted");
        assert!(snap.lookup(AssetId::from_raw(1)).is_some());
        assert!(snap.lookup(AssetId::from_raw(5)).is_none(), "tombstoned");
        assert!(snap.lookup(AssetId::from_raw(6)).is_none(), "absent");
    }

    #[test]
    fn apply_keeps_the_array_sorted_so_the_next_search_is_correct() {
        let mut snap = IndexSnapshot::default();
        for id in [9u64, 1, 5, 3, 7] {
            snap.apply(entry(id, id.saturating_mul(64)));
        }
        let ids: Vec<u64> = snap.entries().iter().map(|e| e.id.raw()).collect();
        assert_eq!(ids, vec![1, 3, 5, 7, 9]);
        // And a re-bind replaces rather than duplicating.
        snap.apply(entry(5, 999));
        assert_eq!(snap.entries().len(), 5);
        assert_eq!(
            snap.lookup(AssetId::from_raw(5)).expect("present").offset,
            ContainerOffset::new(999)
        );
    }
}
