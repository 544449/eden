//! The blob heap's segment files.
//!
//! ```text
//! segment header (4 KiB): magic, format version, segment id, creation time
//! record*: [ 48-byte record header ][ payload bytes ][ pad to 16 ]
//! segment trailer, written at seal: record count, high-water mark, checksum
//! ```
//!
//! **Sealed segments are immutable, forever.** That is the load-bearing
//! invariant of the whole design: it is what makes concurrent reads
//! trivially safe, compaction bounded, retirement refcounted, and partial
//! datasets free. Nothing in this crate reopens a sealed segment for writing.
//!
//! The header is a whole 4 KiB page so that every record in the segment starts
//! on a 16-byte boundary relative to the file, not merely relative to the
//! header, and so the header can grow without moving a byte of payload.
//!
//! # Layout, little-endian
//!
//! Header, at offset 0:
//!
//! | Offset | Size | Field |
//! |---|---|---|
//! | `0x00` | 8 | `magic` = [`SEGMENT_MAGIC`] |
//! | `0x08` | 4 | `format_version` |
//! | `0x0c` | 4 | `segment_id` |
//! | `0x10` | 8 | `created_unix_nanos` |
//! | `0x18` | 8 | `checksum` — XXH3-64 over `0x00..0x18` |
//! | `0x20` | 4064 | zero |
//!
//! Trailer, written once at seal, at the segment's high-water mark:
//!
//! | Offset | Size | Field |
//! |---|---|---|
//! | `0x00` | 8 | `magic` = [`SEGMENT_TRAILER_MAGIC`] |
//! | `0x08` | 8 | `record_count` |
//! | `0x10` | 8 | `high_water` — where the trailer itself begins |
//! | `0x18` | 8 | `checksum` — XXH3-64 over `0x00..0x18` |

use crate::error::FormatError;
use crate::format::{FORMAT_VERSION, Writer, hash64};
use crate::offset::ContainerOffset;
use eden_core::Cursor;

/// Bytes the segment header occupies.
pub const SEGMENT_HEADER_BYTES: usize = 4096;

/// [`SEGMENT_HEADER_BYTES`] as a `u64`, which is what every offset
/// computation actually wants.
pub const SEGMENT_HEADER_BYTES_U64: u64 = 4096;

/// Bytes the seal trailer occupies.
pub const SEGMENT_TRAILER_BYTES: usize = 32;

/// `"EDENSEG\0"`.
pub const SEGMENT_MAGIC: [u8; 8] = *b"EDENSEG\0";

/// `"EDENSEND"`.
pub const SEGMENT_TRAILER_MAGIC: [u8; 8] = *b"EDENSEND";

/// A segment file's 4 KiB header.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SegmentHeader {
    /// Which segment this is; matches the filename's decimal id.
    pub segment_id: u32,
    /// When the segment was created, nanoseconds since the Unix epoch.
    pub created_unix_nanos: u64,
}

impl SegmentHeader {
    /// Serialises the whole 4 KiB header page.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = vec![0u8; SEGMENT_HEADER_BYTES];
        let covered_len = 0x18usize;
        {
            let (covered, _) = out.split_at_mut(covered_len);
            let mut w = Writer::new(covered);
            w.bytes(&SEGMENT_MAGIC);
            w.u32(FORMAT_VERSION);
            w.u32(self.segment_id);
            w.u64(self.created_unix_nanos);
        }
        let checksum = {
            let (covered, _) = out.split_at(covered_len);
            hash64(covered)
        };
        {
            let (_, rest) = out.split_at_mut(covered_len);
            let (slot, _) = rest.split_at_mut(8);
            slot.copy_from_slice(&checksum.to_le_bytes());
        }
        out
    }

    /// Parses a segment header from at least [`SEGMENT_HEADER_BYTES`] bytes.
    ///
    /// # Errors
    ///
    /// - [`FormatError::Cursor`] if fewer than `0x20` bytes are present.
    /// - [`FormatError::BadMagic`] / [`FormatError::UnsupportedVersion`] /
    ///   [`FormatError::ChecksumMismatch`].
    pub fn parse(bytes: &[u8]) -> Result<Self, FormatError> {
        let mut c = Cursor::new(bytes);
        let magic = c.array::<8>()?;
        if magic != SEGMENT_MAGIC {
            return Err(FormatError::BadMagic {
                structure: "segment",
                expected: SEGMENT_MAGIC,
                found: magic,
            });
        }
        let version = c.u32_le()?;
        if version != FORMAT_VERSION {
            return Err(FormatError::UnsupportedVersion {
                found: version,
                supported: FORMAT_VERSION,
            });
        }
        let segment_id = c.u32_le()?;
        let created_unix_nanos = c.u64_le()?;
        let stored = c.u64_le()?;
        let covered = Cursor::new(bytes).take(0x18)?;
        let computed = hash64(covered);
        if computed != stored {
            return Err(FormatError::ChecksumMismatch {
                structure: "segment header",
                stored,
                computed,
            });
        }
        Ok(Self {
            segment_id,
            created_unix_nanos,
        })
    }
}

/// The trailer written when a segment is sealed and becomes immutable.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SegmentTrailer {
    /// Records in the segment, tombstoned ones included.
    pub record_count: u64,
    /// Where the trailer itself begins: the segment's final high-water mark.
    pub high_water: ContainerOffset,
}

impl SegmentTrailer {
    /// Serialises to exactly [`SEGMENT_TRAILER_BYTES`] bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; SEGMENT_TRAILER_BYTES] {
        let mut out = [0u8; SEGMENT_TRAILER_BYTES];
        {
            let (covered, _) = out.split_at_mut(0x18);
            let mut w = Writer::new(covered);
            w.bytes(&SEGMENT_TRAILER_MAGIC);
            w.u64(self.record_count);
            w.u64(self.high_water.get());
        }
        let checksum = {
            let (covered, _) = out.split_at(0x18);
            hash64(covered)
        };
        let (_, tail) = out.split_at_mut(0x18);
        tail.copy_from_slice(&checksum.to_le_bytes());
        out
    }

    /// Parses a seal trailer.
    ///
    /// # Errors
    ///
    /// [`FormatError::Cursor`], [`FormatError::BadMagic`] or
    /// [`FormatError::ChecksumMismatch`].
    pub fn parse(bytes: &[u8]) -> Result<Self, FormatError> {
        let mut c = Cursor::new(bytes);
        let magic = c.array::<8>()?;
        if magic != SEGMENT_TRAILER_MAGIC {
            return Err(FormatError::BadMagic {
                structure: "segment trailer",
                expected: SEGMENT_TRAILER_MAGIC,
                found: magic,
            });
        }
        let record_count = c.u64_le()?;
        let high_water = ContainerOffset::new(c.u64_le()?);
        let stored = c.u64_le()?;
        let covered = Cursor::new(bytes).take(0x18)?;
        let computed = hash64(covered);
        if computed != stored {
            return Err(FormatError::ChecksumMismatch {
                structure: "segment trailer",
                stored,
                computed,
            });
        }
        Ok(Self {
            record_count,
            high_water,
        })
    }
}

/// The filename for a segment id: zero-padded decimal, ASCII only.
///
/// **a filename is never a key.** The name carries the id and nothing
/// else — no asset content, no in-dat path, no decoded game string — so no
/// data can produce a name collision, and no two names in `heap/` are equal
/// after `to_ascii_lowercase`.
#[must_use]
pub fn segment_file_name(segment_id: u32) -> String {
    format!("{segment_id:010}.seg")
}

#[cfg(test)]
mod tests {
    use super::{SEGMENT_TRAILER_BYTES, SegmentHeader, SegmentTrailer, segment_file_name};
    use crate::error::FormatError;
    use crate::offset::ContainerOffset;

    #[test]
    fn header_round_trips() {
        let h = SegmentHeader {
            segment_id: 42,
            created_unix_nanos: 1_700_000_000_000_000_000,
        };
        assert_eq!(SegmentHeader::parse(&h.to_bytes()).expect("parse"), h);
    }

    #[test]
    fn a_damaged_header_fails_its_checksum_rather_than_being_believed() {
        let mut bytes = SegmentHeader {
            segment_id: 42,
            created_unix_nanos: 5,
        }
        .to_bytes();
        let (_, rest) = bytes.split_at_mut(12);
        let (id, _) = rest.split_at_mut(4);
        id.copy_from_slice(&99u32.to_le_bytes());
        assert!(matches!(
            SegmentHeader::parse(&bytes),
            Err(FormatError::ChecksumMismatch { .. })
        ));
    }

    #[test]
    fn a_truncated_header_is_refused_at_every_length() {
        let bytes = SegmentHeader {
            segment_id: 1,
            created_unix_nanos: 0,
        }
        .to_bytes();
        for len in 0..0x20 {
            let (head, _) = bytes.split_at(len);
            assert!(SegmentHeader::parse(head).is_err(), "{len} bytes must fail");
        }
    }

    #[test]
    fn trailer_round_trips_a_high_water_past_four_gibibytes() {
        let t = SegmentTrailer {
            record_count: 1234,
            high_water: ContainerOffset::new(0x1_2345_6789),
        };
        let bytes = t.to_bytes();
        assert_eq!(bytes.len(), SEGMENT_TRAILER_BYTES);
        assert_eq!(SegmentTrailer::parse(&bytes).expect("parse"), t);
    }

    #[test]
    fn segment_names_are_ascii_zero_padded_decimal() {
        assert_eq!(segment_file_name(1), "0000000001.seg");
        assert_eq!(segment_file_name(4_294_967_295), "4294967295.seg");
        // no two names collide under ASCII case folding, which is
        // vacuous while every character is a digit or a lowercase letter --
        // and that vacuity is the property, not an accident.
        let name = segment_file_name(7);
        assert_eq!(name, name.to_ascii_lowercase());
        assert!(name.is_ascii());
    }
}
