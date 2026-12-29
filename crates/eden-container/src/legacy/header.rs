//! The 32-byte archive header.

use super::checksum::crc32;
use super::error::LegacyError;
use eden_core::Cursor;

/// The minimum valid `headerSize`
/// (`< 0x20` is rejected).
const MIN_HEADER_SIZE: u32 = 0x20;

/// The largest `blockSize` the retail client accepts (`v - 1 <= 0xFFFF`).
const MAX_BLOCK_SIZE: u32 = 0x1_0000;

/// The magic is program-dependent: `magic == program id + MAGIC_BASE` for some
/// small program id, not a hardcoded constant.
const MAGIC_BASE: u32 = 0x1a4e_4132;

/// Generous ceiling on program id; the real client uses `1`.
const MAX_PROGRAM_ID: u32 = 0x100;

/// The fixed 32-byte archive header at file offset 0.
///
/// Field layout, offsets and validation rules are the client's.
#[derive(Debug, Clone, Copy)]
pub struct ArchiveHeader {
    /// program id's `+ 0x1a4e4132`. Program-dependent; not a fixed constant.
    pub magic: u32,
    /// Declared header size. `0x20` in retail; the format allows larger for
    /// forward compatibility.
    pub header_size: u32,
    /// Allocation granularity. `0x200` in retail.
    pub block_size: u32,
    /// CRC-32 (IEEE/zlib) over bytes `0x00..0x0C`.
    pub crc: u32,
    /// Absolute byte offset of the MFT.
    pub mft_offset: u64,
    /// Byte length of the MFT.
    pub mft_size: u32,
    /// bit0 = modification in progress, bit1 = corrupt.
    pub flags: u32,
}

impl ArchiveHeader {
    /// Parses and validates the header from its exact 32-byte slice.
    ///
    /// # Errors
    ///
    /// Returns a [`LegacyError`] if the slice is short, the magic is not in
    /// the program id family, `headerSize`/`blockSize` fail their bounds, the
    /// header CRC does not match, or `mftOffset + mftSize` falls outside
    /// `file_len`.
    pub fn parse(bytes: &[u8], file_len: u64) -> Result<Self, LegacyError> {
        // The CRC covers exactly the first 12 bytes (magic, headerSize,
        // blockSize). Taken via the cursor's checked `take`, never a raw
        // range index.
        let crc_region = Cursor::new(bytes).take(12)?;

        let mut c = Cursor::new(bytes);
        let magic = c.u32_le()?;
        let header_size = c.u32_le()?;
        let block_size = c.u32_le()?;
        let crc = c.u32_le()?;
        let mft_offset = c.u64_le()?;
        let mft_size = c.u32_le()?;
        let flags = c.u32_le()?;

        let program_id = magic.checked_sub(MAGIC_BASE);
        if !matches!(program_id, Some(pid) if pid < MAX_PROGRAM_ID) {
            return Err(LegacyError::BadMagic(magic));
        }

        if header_size < MIN_HEADER_SIZE {
            return Err(LegacyError::HeaderTooSmall(header_size));
        }

        let block_size_valid = block_size != 0
            && (block_size & block_size.wrapping_sub(1)) == 0
            && block_size <= MAX_BLOCK_SIZE;
        if !block_size_valid {
            return Err(LegacyError::BadBlockSize(block_size));
        }

        let computed = crc32(crc_region);
        if computed != crc {
            return Err(LegacyError::HeaderCrcMismatch {
                stored: crc,
                computed,
            });
        }

        let mft_end = mft_offset
            .checked_add(u64::from(mft_size))
            .filter(|&end| end <= file_len);
        if mft_end.is_none() {
            return Err(LegacyError::MftOutOfBounds {
                offset: mft_offset,
                size: mft_size,
                file_len,
            });
        }

        Ok(Self {
            magic,
            header_size,
            block_size,
            crc,
            mft_offset,
            mft_size,
            flags,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a syntactically valid 32-byte header for the given
    /// `mft_offset`/`mft_size`, with a correct CRC.
    fn valid_header_bytes(mft_offset: u64, mft_size: u32) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(32);
        bytes.extend_from_slice(&0x1a4e_4133u32.to_le_bytes()); // magic, program id=1
        bytes.extend_from_slice(&0x20u32.to_le_bytes()); // headerSize
        bytes.extend_from_slice(&0x200u32.to_le_bytes()); // blockSize
        // `bytes` currently holds exactly the 12-byte CRC-covered prefix
        // (magic + headerSize + blockSize).
        let crc = crc32(&bytes);
        bytes.extend_from_slice(&crc.to_le_bytes());
        bytes.extend_from_slice(&mft_offset.to_le_bytes());
        bytes.extend_from_slice(&mft_size.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes()); // flags
        assert_eq!(bytes.len(), 32);
        bytes
    }

    #[test]
    fn valid_header_parses() {
        let bytes = valid_header_bytes(64, 100);
        let header = ArchiveHeader::parse(&bytes, 1000).unwrap();
        assert_eq!(header.magic, 0x1a4e_4133);
        assert_eq!(header.mft_offset, 64);
        assert_eq!(header.mft_size, 100);
    }

    #[test]
    fn truncated_header_is_rejected() {
        let bytes = valid_header_bytes(64, 100);
        let err = ArchiveHeader::parse(&bytes[..20], 1000).unwrap_err();
        assert!(matches!(err, LegacyError::Cursor(_)));
    }

    #[test]
    fn bad_magic_is_rejected() {
        let mut bytes = valid_header_bytes(64, 100);
        bytes[0] = 0xff;
        bytes[1] = 0xff;
        bytes[2] = 0xff;
        bytes[3] = 0xff;
        let err = ArchiveHeader::parse(&bytes, 1000).unwrap_err();
        assert!(matches!(err, LegacyError::BadMagic(_)));
    }

    #[test]
    fn non_power_of_two_block_size_is_rejected() {
        let mut bytes = valid_header_bytes(64, 100);
        // Overwrite blockSize (offset 8) with 0x300, not a power of two.
        bytes[8..12].copy_from_slice(&0x300u32.to_le_bytes());
        // CRC no longer matches after the edit — proves the CRC check itself
        // would also catch it, so build a header with a *correct* CRC over
        // the bad blockSize to isolate the block-size check.
        let crc = crc32(&bytes[0..12]);
        bytes[12..16].copy_from_slice(&crc.to_le_bytes());
        let err = ArchiveHeader::parse(&bytes, 1000).unwrap_err();
        assert!(matches!(err, LegacyError::BadBlockSize(0x300)));
    }

    #[test]
    fn crc_mismatch_is_rejected() {
        let mut bytes = valid_header_bytes(64, 100);
        // Flip a byte inside the CRC-covered region without recomputing.
        bytes[4] ^= 0xff;
        let err = ArchiveHeader::parse(&bytes, 1000).unwrap_err();
        assert!(matches!(err, LegacyError::HeaderCrcMismatch { .. }));
    }

    #[test]
    fn mft_range_past_eof_is_rejected() {
        let bytes = valid_header_bytes(900, 200); // 900+200 = 1100 > file_len
        let err = ArchiveHeader::parse(&bytes, 1000).unwrap_err();
        assert!(matches!(err, LegacyError::MftOutOfBounds { .. }));
    }

    #[test]
    fn mft_offset_plus_size_overflow_is_rejected() {
        let bytes = valid_header_bytes(u64::MAX - 10, 1000);
        let err = ArchiveHeader::parse(&bytes, u64::MAX).unwrap_err();
        assert!(matches!(err, LegacyError::MftOutOfBounds { .. }));
    }
}
