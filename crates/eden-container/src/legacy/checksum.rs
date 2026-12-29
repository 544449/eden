//! CRC-32 (IEEE 802.3 / zlib), seeded 0: Eden's one CRC-32, `crc32fast`.
//!
//! The archive header's `zlib.crc32(header[0:12]) == 0x4CCBAD70` is pinned by
//! [`crate::legacy::header::tests`] and the pins below.

/// CRC-32 (IEEE/zlib) over `data`, seeded 0.
#[must_use]
pub(crate) fn crc32(data: &[u8]) -> u32 {
    crc32fast::hash(data)
}

#[cfg(test)]
mod tests {
    use super::crc32;

    #[test]
    fn matches_the_real_game_dat_header_crc() {
        // Bytes 0x00..0x0C of the real header,
        // CRC-32 0x4CCBAD70.
        let header_prefix: [u8; 12] = [
            0x33, 0x41, 0x4e, 0x1a, 0x20, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00,
        ];
        assert_eq!(crc32(&header_prefix), 0x4CCB_AD70);
    }
}
