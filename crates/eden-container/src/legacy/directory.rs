//! The file-id directory: parsing its flat record array and
//! building the `fileId & mask` bucket index used to look up `mftIndex`.
//!
//! The on-disk directory has no hash table in it — only a flat
//! `{u32 fileId; u32 mftIndex}[]`. The hash mask and the bucket array are
//! the client's own in-memory structure, built after reading those
//! records. Eden rebuilds an equivalent structure — same lookup semantics
//! (`bucket = fileId & mask`, then an exact `fileId` compare within the bucket)
//! — using a `Vec` of buckets, because nothing outside the storage layer
//! observes which representation was used, only what `find` returns.

use super::error::LegacyError;
use eden_core::Cursor;

/// One live `{fileId, mftIndex}` record from the on-disk directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirectoryRecord {
    /// The game's file id.
    pub file_id: u32,
    /// The MFT slot this file id resolves to (the head of its stream chain).
    pub mft_index: u32,
}

/// Parses the directory's flat record array, skipping free-list and
/// otherwise-invalid slots, as the client does.
///
/// # Errors
///
/// - [`LegacyError::DirSizeNotMultipleOf8`] if `bytes.len()` is not a
///   multiple of 8.
/// - [`eden_core::CursorError`] (via [`LegacyError::Cursor`]) on truncation,
///   which cannot actually happen here since `count` is derived from
///   `bytes.len()` itself, not from a separately declared field.
pub(crate) fn parse(bytes: &[u8]) -> Result<Vec<DirectoryRecord>, LegacyError> {
    if !bytes.len().is_multiple_of(8) {
        let len = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
        return Err(LegacyError::DirSizeNotMultipleOf8(len));
    }
    let count = bytes.len().checked_div(8).unwrap_or(0);
    let mut c = Cursor::new(bytes);
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let file_id = c.u32_le()?;
        let mft_index_raw = c.u32_le()?;

        // The client skips records with fileId == 0 and records with
        // (int)mftIndex <= 0. The signed reinterpret is its rule, replicated
        // deliberately.
        if file_id == 0 {
            continue;
        }
        #[allow(
            clippy::cast_possible_wrap,
            reason = "deliberately replicating the client's signed `mftIndex <= 0` \
                      check, not an accidental cast"
        )]
        let signed = mft_index_raw as i32;
        if signed <= 0 {
            continue;
        }

        out.push(DirectoryRecord {
            file_id,
            mft_index: mft_index_raw,
        });
    }
    Ok(out)
}

/// A valid bucket mask is always `2^n - 1`: `mask + 1` is a power of two.
/// Exercised directly by a unit test below; the normal build path can never
/// produce an invalid one, since it is always `next_power_of_two() - 1`.
#[must_use]
pub(crate) fn is_valid_bucket_mask(mask: u32) -> bool {
    u64::from(mask)
        .checked_add(1)
        .is_some_and(u64::is_power_of_two)
}

/// `fileId -> mftIndex` lookup, mirroring the client's:
/// `bucket = fileId & mask`,
/// then a linear exact-`fileId` compare within the bucket.
///
/// Crate-internal: [`archive::LegacyArchive`](super::archive::LegacyArchive)
/// wraps this rather than exposing it directly.
#[derive(Debug)]
pub(crate) struct DirIndex {
    mask: u32,
    buckets: Vec<Vec<DirectoryRecord>>,
}

impl DirIndex {
    /// Builds the index from the directory's live records.
    ///
    /// # Errors
    ///
    /// [`LegacyError::HashTableTooLarge`] if `records.len()` has no
    /// representable next-power-of-two bucket count (unreachable for any
    /// directory that fits in a real file — `records.len()` is bounded by
    /// the actual directory buffer already read, never by an independently
    /// declared count).
    pub(crate) fn build(records: Vec<DirectoryRecord>) -> Result<Self, LegacyError> {
        let capacity = records
            .len()
            .max(1)
            .checked_next_power_of_two()
            .ok_or(LegacyError::HashTableTooLarge(records.len()))?;
        let capacity_u32 =
            u32::try_from(capacity).map_err(|_| LegacyError::HashTableTooLarge(records.len()))?;
        // `capacity_u32 >= 1` always (`.max(1)` above), so this never
        // actually saturates; `saturating_sub` keeps the guarantee
        // mechanical rather than merely believed.
        let mask = capacity_u32.saturating_sub(1);

        if !is_valid_bucket_mask(mask) {
            return Err(LegacyError::InvalidBucketMask(mask));
        }

        let mut buckets: Vec<Vec<DirectoryRecord>> = (0..capacity).map(|_| Vec::new()).collect();
        for record in records {
            let bucket = (record.file_id & mask) as usize;
            match buckets.get_mut(bucket) {
                Some(b) => b.push(record),
                // Unreachable: `bucket = file_id & mask` is always `< capacity`
                // by construction (`mask == capacity - 1`). Kept as a `Result`
                // rather than a panic per the no-panic rule.
                None => return Err(LegacyError::InvalidBucketMask(mask)),
            }
        }

        Ok(Self { mask, buckets })
    }

    /// Looks up the `mftIndex` a `fileId` resolves to, or `None` if no live
    /// directory record names it.
    #[must_use]
    pub(crate) fn find(&self, file_id: u32) -> Option<u32> {
        let bucket = (file_id & self.mask) as usize;
        self.buckets
            .get(bucket)?
            .iter()
            .find(|r| r.file_id == file_id)
            .map(|r| r.mft_index)
    }

    /// Number of live records the index holds.
    #[must_use]
    pub(crate) fn len(&self) -> usize {
        self.buckets.iter().map(Vec::len).sum()
    }

    /// All live directory records, for enumeration
    /// (`archive::LegacyArchive::directory_records`).
    pub(crate) fn iter(&self) -> impl Iterator<Item = &DirectoryRecord> {
        self.buckets.iter().flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record_bytes(file_id: u32, mft_index: u32) -> [u8; 8] {
        let mut b = [0u8; 8];
        b[0..4].copy_from_slice(&file_id.to_le_bytes());
        b[4..8].copy_from_slice(&mft_index.to_le_bytes());
        b
    }

    #[test]
    fn parses_live_records_and_skips_free_and_negative() {
        let mut bytes = Vec::new();
        bytes.extend(record_bytes(0, 5)); // free-list: fileId == 0, skip
        bytes.extend(record_bytes(42, 7)); // live
        bytes.extend(record_bytes(43, 0)); // mftIndex <= 0 as signed, skip
        bytes.extend(record_bytes(44, 9)); // live

        let records = parse(&bytes).unwrap();
        assert_eq!(records.len(), 2);
        assert_eq!(
            records[0],
            DirectoryRecord {
                file_id: 42,
                mft_index: 7
            }
        );
        assert_eq!(
            records[1],
            DirectoryRecord {
                file_id: 44,
                mft_index: 9
            }
        );
    }

    #[test]
    fn size_not_multiple_of_eight_is_rejected() {
        let bytes = vec![0u8; 7];
        let err = parse(&bytes).unwrap_err();
        assert!(matches!(err, LegacyError::DirSizeNotMultipleOf8(7)));
    }

    #[test]
    fn dir_index_find_round_trips() {
        let records = vec![
            DirectoryRecord {
                file_id: 1,
                mft_index: 10,
            },
            DirectoryRecord {
                file_id: 100_000,
                mft_index: 20,
            },
            DirectoryRecord {
                file_id: 3,
                mft_index: 30,
            },
        ];
        let idx = DirIndex::build(records).unwrap();
        assert_eq!(idx.find(1), Some(10));
        assert_eq!(idx.find(100_000), Some(20));
        assert_eq!(idx.find(3), Some(30));
        assert_eq!(idx.find(999), None);
        assert_eq!(idx.len(), 3);
    }

    #[test]
    fn bucket_mask_that_is_not_two_n_minus_one_is_rejected() {
        // 0b101 + 1 = 0b110, not a power of two.
        assert!(!is_valid_bucket_mask(0b101));
        // 0, 1, 3, 7, ... (2^n - 1) are all valid.
        assert!(is_valid_bucket_mask(0));
        assert!(is_valid_bucket_mask(1));
        assert!(is_valid_bucket_mask(0b111));
        assert!(is_valid_bucket_mask(u32::MAX)); // 2^32 - 1
    }
}
