//! The 48-byte heap record header.
//!
//! ```text
//! record*: [ 48-byte record header ][ payload bytes ][ pad to 16 ]
//! ```
//!
//! The header duplicates what the index already knows, deliberately: it makes
//! the heap **self-describing**, so a lost index is rebuildable by a linear
//! scan, and it means a read can verify what it got without consulting
//! anything else. A disagreement between the two is therefore a real signal
//! ([`FormatError::RecordIndexDisagreement`]) and never something to resolve
//! by preferring one side.
//!
//! # Layout, little-endian
//!
//! Field *offsets* and endianness are explicitly free to change before the
//! container format ships; the **field set** and the 48-byte width are frozen.
//!
//! | Offset | Size | Field |
//! |---|---|---|
//! | `0x00` | 4 | `magic` = [`RECORD_MAGIC`] |
//! | `0x04` | 1 | `codec` (a closed set) |
//! | `0x05` | 1 | `flags` — bit 0 tombstone |
//! | `0x06` | 2 | `_reserved`, written zero, validated |
//! | `0x08` | 8 | `id` ([`AssetId`]) |
//! | `0x10` | 4 | `stored_len` |
//! | `0x14` | 4 | `plain_len` |
//! | `0x18` | 8 | `stored_xxh3_64` over the **stored** bytes |
//! | `0x20` | 16 | `content_digest`, XXH3-128 over the **uncompressed** payload |
//!
//! The two hashes are two of the read path's three checks and are **never
//! interchangeable**: the XXH3-64 is over the stored bytes and detects a bad
//! disk or a torn write; the XXH3-128 is over the uncompressed payload, is
//! the dedup key, and detects the wrong asset. Neither is
//! cryptographic and neither is a trust boundary against a hostile service.
//!
//! # The five parser questions
//!
//! 1. **Minimum valid input:** 48 bytes carrying [`RECORD_MAGIC`].
//! 2. **Maximum allocation:** none here. `RecordHeader::parse` reads 48 stack
//!    bytes and allocates nothing; the *caller* sizes a payload buffer from
//!    `stored_len`/`plain_len`, which are bounded against [`MAX_STORED_BYTES`]
//!    by [`RecordHeader::parse`] before they are returned.
//! 3. **Truncation:** [`eden_core::CursorErrorKind::Truncated`], via the
//!    bounded cursor. Nothing is read past the buffer.
//! 4. **Unknown version:** a record header carries no version. The container's
//!    version lives in the superblock and is checked before any segment byte
//!    is read, which is what makes a version-free record
//!    header sound.
//! 5. **Invalid offset:** a record header holds no offsets. Where it *is* — the
//!    index entry's `offset` — is bounds-checked against the segment file's
//!    real length by the reader before this parser sees a byte.

use crate::error::FormatError;
use crate::format::codec::Codec;
use eden_core::{AssetId, Cursor};

/// Bytes a record header occupies. Frozen at 48.
pub const RECORD_HEADER_BYTES: usize = 48;

/// Records are padded to this alignment, so a linear rebuild scan can
/// step from one record to the next without trusting an inner length twice.
pub const RECORD_ALIGN: u64 = 16;

/// `"EDRC"`, little-endian. Not a version — a landmark, so the linear rebuild
/// scan has something to resynchronise on.
pub const RECORD_MAGIC: u32 = u32::from_le_bytes(*b"EDRC");

/// Largest payload this container will store or decompress.
///
/// Deliberately a **separate constant** from the protocol's ceiling,
/// `eden-network`'s `MAX_DECLARED_BYTES`, whose value is the retail client's: `0 < x < 0x3f00001`.
/// The two must not be unified: they are two names with two justifications that happen to agree
/// today, and deduplicating them would move the protocol's bound into storage's keeping.
///
/// **The test here is `>=`, so the largest value accepted is 66,060,287** —
/// one byte stricter than the wire, which must accept `0x3f00000` because
/// retail does. That asymmetry is deliberate.
pub const MAX_STORED_BYTES: u64 = 0x3f0_0000;

/// Bit 0 of `flags`: the record is superseded and may be dropped by
/// compaction.
pub const FLAG_TOMBSTONE: u8 = 1 << 0;

/// A record header, as it sits at the front of every heap record.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RecordHeader {
    /// The asset these bytes are.
    pub id: AssetId,
    /// How the payload is stored.
    pub codec: Codec,
    /// Bit flags; see [`FLAG_TOMBSTONE`].
    pub flags: u8,
    /// Bytes on disk, immediately after this header.
    pub stored_len: u32,
    /// Bytes after decompression. **The allocation bound**, and it comes from
    /// here or from the index — never from the compressed stream.
    pub plain_len: u32,
    /// XXH3-64 over the `stored_len` bytes that follow.
    pub stored_hash: u64,
    /// XXH3-128 over the uncompressed payload.
    pub content_digest: [u8; 16],
}

impl RecordHeader {
    /// Serialises to exactly [`RECORD_HEADER_BYTES`] bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; RECORD_HEADER_BYTES] {
        let mut out = [0u8; RECORD_HEADER_BYTES];
        let mut w = super::Writer::new(&mut out);
        w.u32(RECORD_MAGIC);
        w.u8(self.codec.to_u8());
        w.u8(self.flags);
        w.u16(0); // _reserved
        w.u64(self.id.raw());
        w.u32(self.stored_len);
        w.u32(self.plain_len);
        w.u64(self.stored_hash);
        w.bytes(&self.content_digest);
        out
    }

    /// Parses a record header from the front of `cursor`.
    ///
    /// Both lengths are bounded against [`MAX_STORED_BYTES`] here, **before**
    /// they are returned to a caller that would size a buffer with them. That
    /// is this layer bounding a length against its own ceiling — it is not,
    /// and must never be cited as, the check that belongs to
    /// `eden-network` for the attacker-controlled wire length.
    ///
    /// # Errors
    ///
    /// - [`FormatError::Cursor`] on truncation.
    /// - [`FormatError::BadMagic`] if the leading 4 bytes are not
    ///   [`RECORD_MAGIC`].
    /// - [`FormatError::UnknownCodec`] for a codec outside `{0, 1}`.
    /// - [`FormatError::ReservedBytesNotZero`] if the two reserved bytes are
    ///   populated.
    /// - [`FormatError::DeclaredSizeExceedsLimit`] if either length is at or
    ///   above [`MAX_STORED_BYTES`].
    pub fn parse(cursor: &mut Cursor<'_>) -> Result<Self, FormatError> {
        let magic = cursor.u32_le()?;
        if magic != RECORD_MAGIC {
            let found = magic.to_le_bytes();
            return Err(FormatError::BadMagic {
                structure: "record",
                expected: pad8(RECORD_MAGIC.to_le_bytes()),
                found: pad8(found),
            });
        }
        let codec = Codec::from_u8(cursor.u8()?)?;
        let flags = cursor.u8()?;
        let reserved = cursor.u16_le()?;
        if reserved != 0 {
            return Err(FormatError::ReservedBytesNotZero {
                index: u32::MAX, // not an index entry; the record's own reserve
                reserved: reserved.to_le_bytes(),
            });
        }
        let id = AssetId::from_raw(cursor.u64_le()?);
        let stored_len = cursor.u32_le()?;
        let plain_len = cursor.u32_le()?;
        let stored_hash = cursor.u64_le()?;
        let content_digest = cursor.array::<16>()?;

        for declared in [stored_len, plain_len] {
            if u64::from(declared) >= MAX_STORED_BYTES {
                return Err(FormatError::DeclaredSizeExceedsLimit {
                    declared: u64::from(declared),
                    limit: MAX_STORED_BYTES,
                });
            }
        }

        Ok(Self {
            id,
            codec,
            flags,
            stored_len,
            plain_len,
            stored_hash,
            content_digest,
        })
    }

    /// Parses a record header from the front of `bytes`.
    ///
    /// The [`Cursor`]-taking [`Self::parse`] is what the reader uses, since it
    /// keeps parsing a record and its payload on one cursor. This is for
    /// callers holding a bare slice — notably the fuzz target, which cannot
    /// name `eden_core`.
    ///
    /// # Errors
    ///
    /// As [`Self::parse`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, FormatError> {
        Self::parse(&mut Cursor::new(bytes))
    }

    /// Whether this record has been superseded.
    #[must_use]
    pub const fn is_tombstone(&self) -> bool {
        self.flags & FLAG_TOMBSTONE != 0
    }
}

/// Widens a 4-byte tag to the 8-byte shape [`FormatError::BadMagic`] carries,
/// so one variant serves both the 4-byte record tag and the 8-byte structure
/// magics without a second variant that says the same thing.
fn pad8(tag: [u8; 4]) -> [u8; 8] {
    let mut out = [0u8; 8];
    let (head, _) = out.split_at_mut(4);
    head.copy_from_slice(&tag);
    out
}

/// Bytes a record occupies including its header and its padding to
/// [`RECORD_ALIGN`].
///
/// # Errors
///
/// [`FormatError::DeclaredSizeExceedsLimit`] if `stored_len` is at or above
/// [`MAX_STORED_BYTES`]; the arithmetic below cannot overflow once that holds,
/// and is written checked anyway rather than argued safe.
pub fn record_span(stored_len: u32) -> Result<u64, FormatError> {
    if u64::from(stored_len) >= MAX_STORED_BYTES {
        return Err(FormatError::DeclaredSizeExceedsLimit {
            declared: u64::from(stored_len),
            limit: MAX_STORED_BYTES,
        });
    }
    let header = u64::try_from(RECORD_HEADER_BYTES).unwrap_or(u64::MAX);
    let unpadded =
        header
            .checked_add(u64::from(stored_len))
            .ok_or(FormatError::DeclaredSizeExceedsLimit {
                declared: u64::from(stored_len),
                limit: MAX_STORED_BYTES,
            })?;
    Ok(align_up(unpadded))
}

/// Rounds `n` up to the next multiple of [`RECORD_ALIGN`], saturating rather
/// than wrapping.
fn align_up(n: u64) -> u64 {
    let rem = n % RECORD_ALIGN;
    if rem == 0 {
        n
    } else {
        n.saturating_add(RECORD_ALIGN.saturating_sub(rem))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        FLAG_TOMBSTONE, MAX_STORED_BYTES, RECORD_HEADER_BYTES, RecordHeader, align_up, record_span,
    };
    use crate::error::FormatError;
    use crate::format::codec::Codec;
    use eden_core::{AssetId, Cursor};

    fn sample() -> RecordHeader {
        RecordHeader {
            id: AssetId::from_raw(0x0102_0304_0506_0708),
            codec: Codec::Lz4Block,
            flags: 0,
            stored_len: 1234,
            plain_len: 4096,
            stored_hash: 0xDEAD_BEEF_CAFE_F00D,
            content_digest: [0x11; 16],
        }
    }

    #[test]
    fn round_trips_through_bytes() {
        let header = sample();
        let bytes = header.to_bytes();
        let mut cursor = Cursor::new(&bytes);
        assert_eq!(RecordHeader::parse(&mut cursor).expect("parse"), header);
        assert!(cursor.is_empty(), "parse must consume the whole header");
    }

    #[test]
    fn a_truncated_header_is_rejected_at_every_length() {
        let bytes = sample().to_bytes();
        for len in 0..RECORD_HEADER_BYTES {
            let (head, _) = bytes.split_at(len);
            let mut cursor = Cursor::new(head);
            assert!(
                RecordHeader::parse(&mut cursor).is_err(),
                "a {len}-byte header must not parse"
            );
        }
    }

    #[test]
    fn a_wrong_magic_is_rejected() {
        let mut bytes = sample().to_bytes();
        let (head, _) = bytes.split_at_mut(4);
        head.copy_from_slice(b"XXXX");
        let mut cursor = Cursor::new(&bytes);
        assert!(matches!(
            RecordHeader::parse(&mut cursor),
            Err(FormatError::BadMagic { .. })
        ));
    }

    #[test]
    fn the_forbidden_retail_codec_is_rejected_in_a_record() {
        let mut bytes = sample().to_bytes();
        let (_, rest) = bytes.split_at_mut(4);
        let (codec_byte, _) = rest.split_at_mut(1);
        codec_byte.copy_from_slice(&[2]);
        let mut cursor = Cursor::new(&bytes);
        assert_eq!(
            RecordHeader::parse(&mut cursor),
            Err(FormatError::UnknownCodec(2))
        );
    }

    #[test]
    fn non_zero_reserved_bytes_are_rejected_rather_than_ignored() {
        // The reserved bytes are validated. Without this the version gate protects
        // an old reader from a new writer and nothing protects a reader from a
        // same-version writer that populated the field.
        let mut bytes = sample().to_bytes();
        let (_, rest) = bytes.split_at_mut(6);
        let (reserved, _) = rest.split_at_mut(2);
        reserved.copy_from_slice(&[0xFF, 0x00]);
        let mut cursor = Cursor::new(&bytes);
        assert!(matches!(
            RecordHeader::parse(&mut cursor),
            Err(FormatError::ReservedBytesNotZero { .. })
        ));
    }

    #[test]
    fn a_length_at_the_ceiling_is_refused_before_any_caller_allocates() {
        let mut header = sample();
        header.plain_len = u32::try_from(MAX_STORED_BYTES).expect("ceiling fits u32");
        let bytes = header.to_bytes();
        let mut cursor = Cursor::new(&bytes);
        assert_eq!(
            RecordHeader::parse(&mut cursor),
            Err(FormatError::DeclaredSizeExceedsLimit {
                declared: MAX_STORED_BYTES,
                limit: MAX_STORED_BYTES,
            })
        );
    }

    #[test]
    fn tombstone_flag_reads_back() {
        let mut header = sample();
        header.flags = FLAG_TOMBSTONE;
        let bytes = header.to_bytes();
        let mut cursor = Cursor::new(&bytes);
        assert!(
            RecordHeader::parse(&mut cursor)
                .expect("parse")
                .is_tombstone()
        );
        assert!(!sample().is_tombstone());
    }

    #[test]
    fn record_span_includes_the_header_and_pads_to_sixteen() {
        assert_eq!(record_span(0).expect("span"), 48);
        assert_eq!(record_span(1).expect("span"), 64);
        assert_eq!(record_span(16).expect("span"), 64);
        assert_eq!(record_span(17).expect("span"), 80);
    }

    #[test]
    fn record_span_refuses_a_length_at_the_ceiling() {
        let over = u32::try_from(MAX_STORED_BYTES).expect("fits u32");
        assert!(record_span(over).is_err());
        assert!(record_span(u32::MAX).is_err());
    }

    #[test]
    fn align_up_saturates_rather_than_wrapping() {
        assert_eq!(align_up(0), 0);
        assert_eq!(align_up(1), 16);
        assert_eq!(align_up(u64::MAX), u64::MAX);
    }
}
