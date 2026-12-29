//! The MFT: a header record followed by an array of 24-byte entries.

use super::error::LegacyError;
use eden_core::Cursor;

/// The magic tag that opens the MFT header record (entry index 0).
const MFT_TAG: &[u8; 4] = b"Mft\x1a";

/// The on-disk stride of one MFT entry, in bytes.
const ENTRY_STRIDE: usize = 24;

/// `alloc.flags` bit0: the slot holds a live entry, not a free one.
pub const FLAG_ENTRY_USED: u8 = 1 << 0;

/// `alloc.flags` bit1: this slot is the head of its file's stream chain.
pub const FLAG_FIRST_STREAM: u8 = 1 << 1;

/// One 24-byte MFT entry (any slot except index 0, the header record).
#[derive(Debug, Clone, Copy)]
pub struct MftEntry {
    /// Absolute byte offset of the payload.
    pub offset: u64,
    /// On-disk (post-compression) payload size.
    pub size: u32,
    /// `8` = compressed, `0` = stored. Any other value is rejected when the
    /// payload is actually read.
    pub compression: u16,
    /// `FLAG_ENTRY_USED` / `FLAG_FIRST_STREAM`.
    pub flags: u8,
    /// Stream number within this file's chain.
    pub stream_index: u8,
    /// Next entry in this file's stream chain, or `0` at the end.
    pub next_mft_index: u32,
    /// CRC-32 of the on-disk payload bytes.
    pub crc: u32,
}

impl MftEntry {
    /// Whether `FLAG_ENTRY_USED` is set.
    #[must_use]
    pub const fn is_used(&self) -> bool {
        self.flags & FLAG_ENTRY_USED != 0
    }

    /// Whether `FLAG_FIRST_STREAM` is set.
    #[must_use]
    pub const fn is_first_stream(&self) -> bool {
        self.flags & FLAG_FIRST_STREAM != 0
    }

    fn parse(c: &mut Cursor<'_>) -> Result<Self, LegacyError> {
        let offset = c.u64_le()?;
        let size = c.u32_le()?;
        let compression = c.u16_le()?;
        let flags = c.u8()?;
        let stream_index = c.u8()?;
        let next_mft_index = c.u32_le()?;
        let crc = c.u32_le()?;
        Ok(Self {
            offset,
            size,
            compression,
            flags,
            stream_index,
            next_mft_index,
            crc,
        })
    }
}

/// The parsed MFT: entry 0 (the header record) is never a real entry, so slot 0
/// is always `None`.
///
/// Indexed directly by `mftIndex`: `entries[i]` is slot `i`.
///
/// Crate-internal: [`archive::LegacyArchive`](super::archive::LegacyArchive)
/// wraps this rather than exposing it directly.
pub(crate) type MftTable = Vec<Option<MftEntry>>;

/// Parses the whole MFT buffer: the header record, then `entryCount - 1`
/// entries.
///
/// # Errors
///
/// - [`LegacyError::BadMftMagic`] if the header record's tag is not
///   `"Mft\x1a"`.
/// - [`LegacyError::MftEntryCountZero`] if `entryCount == 0` (no room for the
///   header record that was just read).
/// - [`LegacyError::BadMftEntryCount`] if `(entryCount - 1) * 24` does not
///   fit in what remains of `bytes` after the header record — this is the
///   overflow/implausible-count guard: `entryCount` is a `u32` read straight
///   from the file, and is bounded here against the buffer actually in hand
///   before it sizes anything.
/// - [`eden_core::CursorError`] (via [`LegacyError::Cursor`]) on truncation.
pub(crate) fn parse(bytes: &[u8]) -> Result<MftTable, LegacyError> {
    let mut c = Cursor::new(bytes);
    c.tag(MFT_TAG).map_err(|_| LegacyError::BadMftMagic)?;
    c.skip(8)?; // two unknown u32s
    let entry_count = c.u32_le()?;
    c.skip(8)?; // two more unknown/reserved u32s

    let remaining_records = entry_count
        .checked_sub(1)
        .ok_or(LegacyError::MftEntryCountZero(entry_count))?;

    // The allocation guard: validates `remaining_records * ENTRY_STRIDE`
    // against what is actually left in `bytes`, catching both a
    // multiplication overflow and a count too large for the buffer, before
    // anything is allocated. Returns the *count*, not a byte length
    // (`eden_core::Cursor::bounded_count`).
    let count = usize::try_from(remaining_records).unwrap_or(usize::MAX);
    let count =
        c.bounded_count(count, ENTRY_STRIDE)
            .map_err(|_| LegacyError::BadMftEntryCount {
                count: entry_count,
                mft_size: u32::try_from(bytes.len()).unwrap_or(u32::MAX),
            })?;

    let mut entries: MftTable = Vec::with_capacity(count.saturating_add(1));
    entries.push(None); // slot 0: the header record, not a real entry.
    for _ in 0..count {
        entries.push(Some(MftEntry::parse(&mut c)?));
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry_bytes(
        offset: u64,
        size: u32,
        compression: u16,
        flags: u8,
        stream_index: u8,
        next_mft_index: u32,
        crc: u32,
    ) -> Vec<u8> {
        let mut b = Vec::with_capacity(ENTRY_STRIDE);
        b.extend_from_slice(&offset.to_le_bytes());
        b.extend_from_slice(&size.to_le_bytes());
        b.extend_from_slice(&compression.to_le_bytes());
        b.push(flags);
        b.push(stream_index);
        b.extend_from_slice(&next_mft_index.to_le_bytes());
        b.extend_from_slice(&crc.to_le_bytes());
        assert_eq!(b.len(), ENTRY_STRIDE);
        b
    }

    fn header_bytes(entry_count: u32) -> Vec<u8> {
        let mut b = Vec::with_capacity(ENTRY_STRIDE);
        b.extend_from_slice(MFT_TAG);
        b.extend_from_slice(&0x922Fu32.to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&entry_count.to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes());
        assert_eq!(b.len(), ENTRY_STRIDE);
        b
    }

    #[test]
    fn valid_mft_with_two_entries_parses() {
        let mut bytes = header_bytes(3); // header + 2 entries
        bytes.extend(entry_bytes(512, 100, 0, FLAG_ENTRY_USED, 0, 0, 0xdead_beef));
        bytes.extend(entry_bytes(
            1024,
            200,
            8,
            FLAG_ENTRY_USED,
            1,
            0,
            0xcafe_babe,
        ));

        let table = parse(&bytes).unwrap();
        assert_eq!(table.len(), 3);
        assert!(table[0].is_none());
        let e1 = table[1].unwrap();
        assert_eq!(e1.offset, 512);
        assert_eq!(e1.size, 100);
        assert!(e1.is_used());
        let e2 = table[2].unwrap();
        assert_eq!(e2.compression, 8);
        assert_eq!(e2.stream_index, 1);
    }

    #[test]
    fn truncated_mft_is_rejected() {
        let mut bytes = header_bytes(3);
        bytes.extend(entry_bytes(512, 100, 0, FLAG_ENTRY_USED, 0, 0, 0xdead_beef));
        // Missing the second entry entirely.
        let err = parse(&bytes).unwrap_err();
        assert!(matches!(err, LegacyError::BadMftEntryCount { .. }));
    }

    #[test]
    fn entry_count_that_would_overflow_is_rejected() {
        let bytes = header_bytes(u32::MAX);
        let err = parse(&bytes).unwrap_err();
        assert!(matches!(err, LegacyError::BadMftEntryCount { .. }));
    }

    #[test]
    fn entry_count_zero_is_rejected() {
        let bytes = header_bytes(0);
        let err = parse(&bytes).unwrap_err();
        assert!(matches!(err, LegacyError::MftEntryCountZero(0)));
    }

    #[test]
    fn bad_mft_magic_is_rejected() {
        let mut bytes = header_bytes(1);
        bytes[0] = b'X';
        let err = parse(&bytes).unwrap_err();
        assert!(matches!(err, LegacyError::BadMftMagic));
    }

    // Property tests: `entry_count` is an attacker-controlled `u32` that
    // directly sizes a `Vec<Option<MftEntry>>` allocation — exactly the class
    // of input `bounded_count` exists to guard. Checked against
    // structured-random input rather than hand-picked cases.
    mod properties {
        use super::{MFT_TAG, header_bytes, parse};

        quickcheck::quickcheck! {
            /// No byte sequence whatsoever makes `parse` panic.
            fn qc_parse_never_panics_on_arbitrary_bytes(bytes: Vec<u8>) -> bool {
                let _ = parse(&bytes);
                true
            }

            /// A well-formed header (valid magic, arbitrary `entryCount`)
            /// followed by arbitrary trailing bytes never panics, however
            /// large `entryCount` claims to be — the allocation guard must
            /// reject it before `Vec::with_capacity` ever sees it.
            fn qc_parse_never_panics_with_valid_magic(entry_count: u32, tail: Vec<u8>) -> bool {
                let mut buf = header_bytes(entry_count);
                buf.extend(tail);
                let _ = parse(&buf);
                true
            }

            /// A malformed magic is always rejected as `BadMftMagic`,
            /// regardless of what follows it.
            fn qc_bad_magic_is_always_rejected_the_same_way(first_byte: u8, rest: Vec<u8>) -> bool {
                if first_byte == MFT_TAG[0] {
                    return true; // not the case under test
                }
                let mut buf = vec![first_byte];
                buf.extend(rest);
                matches!(parse(&buf), Err(super::LegacyError::BadMftMagic))
            }
        }
    }
}
