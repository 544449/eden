//! The client's decompressor on one caller-held buffer, for a crate that
//! may not name `eden-compress`: the launcher's art, packed in the game executable's
//! `.data` (the image def `{w, h, packedLen, ptr, rawLen}`): a narrow function here,
//! no new edge to the codec.
//!
//! - **Minimum valid input:** `raw_len >= 1`; `packed` no longer than
//!   `raw_len` (equal lengths are the stored case, a copy).
//! - **Maximum allocation:** `raw_len` bytes, refused above [`MAX_UNPACKED`]
//!   **before** anything is allocated. The length is the caller's (the def's
//!   `rawLen`), never read from `packed`.
//! - **Truncation, an unknown format, an invalid back-reference:**
//!   [`UnpackError::Corrupt`], and the buffer is dropped (never returned
//!   half-written).
//!
//! Eden-original wrapper over `eden-compress` (whose provenance note covers
//! the codec).

/// The largest unpacked length [`unpack_cmp`] allocates: 16 MiB. The
/// launcher's largest image is 512×360 DXT1 = 92,160 bytes.
pub const MAX_UNPACKED: usize = 16 << 20;

/// Why [`unpack_cmp`] refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UnpackError {
    /// `raw_len` is zero.
    #[error("the unpacked length is zero")]
    Empty,
    /// `raw_len` is above [`MAX_UNPACKED`].
    #[error("the unpacked length {raw_len} is above the {max}-byte cap")]
    TooLarge {
        /// The length asked for.
        raw_len: usize,
        /// [`MAX_UNPACKED`].
        max: usize,
    },
    /// The packed bytes do not decode to exactly `raw_len` bytes.
    #[error("the packed bytes do not decode: {reason}")]
    Corrupt {
        /// The codec's reason (no payload bytes).
        reason: String,
    },
}

/// Decompresses `packed`: `raw_len` bytes, or why not (module docs).
///
/// # Errors
///
/// [`UnpackError`].
pub fn unpack_cmp(packed: &[u8], raw_len: usize) -> Result<Vec<u8>, UnpackError> {
    if raw_len == 0 {
        return Err(UnpackError::Empty);
    }
    if raw_len > MAX_UNPACKED {
        return Err(UnpackError::TooLarge {
            raw_len,
            max: MAX_UNPACKED,
        });
    }
    let mut out = vec![0; raw_len];
    eden_compress::decompress_into(packed, &mut out, None).map_err(|e| UnpackError::Corrupt {
        reason: e.to_string(),
    })?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{MAX_UNPACKED, UnpackError, unpack_cmp};

    /// Equal lengths are the stored case (the folder icon's def: 128 packed,
    /// 128 raw): a copy.
    ///
    /// Fails when equal lengths are decoded: the bytes read as a Huffman stream
    /// and fail or differ.
    #[test]
    fn equal_lengths_are_copied() {
        let bytes: Vec<u8> = (0..128u8).collect();
        assert_eq!(unpack_cmp(&bytes, 128), Ok(bytes));
    }

    /// The caps come before the allocation: zero, and one above the cap, are
    /// refused with nothing allocated (the test would abort otherwise on a
    /// 4 GiB ask, which is the adversarial case).
    ///
    /// Fails without the `MAX_UNPACKED` check: `vec![0; usize::MAX / 2]`
    /// aborts.
    #[test]
    fn a_zero_or_oversized_length_is_refused_before_allocating() {
        assert_eq!(unpack_cmp(&[], 0), Err(UnpackError::Empty));
        assert!(matches!(
            unpack_cmp(&[0; 4], MAX_UNPACKED + 1),
            Err(UnpackError::TooLarge { .. })
        ));
        assert!(matches!(
            unpack_cmp(&[0; 4], usize::MAX >> 1),
            Err(UnpackError::TooLarge { .. })
        ));
    }

    /// Packed longer than raw, and an unknown format nibble (the top four bits
    /// of the first little-endian word, `0xF` here), are `Corrupt`.
    ///
    /// Fails when `out` is returned although the codec failed.
    #[test]
    fn longer_or_unknown_format_packed_bytes_are_corrupt() {
        assert!(matches!(
            unpack_cmp(&[0; 9], 8),
            Err(UnpackError::Corrupt { .. })
        ));
        let unknown = [0, 0, 0, 0xF0, 0, 0, 0, 0];
        assert!(matches!(
            unpack_cmp(&unknown, 64),
            Err(UnpackError::Corrupt { .. })
        ));
    }
}
