//! The server's message-of-the-day
//! file, `AtoC 23 MotdTextResponse`.
//!
//! | Here | Client |
//! |---|---|
//! | [`crc32`] | a CRC-32 over the cached file at the first `AtoC 1` (the registration response), sent as `CtoA 35` |
//! | [`MotdStream`] | each chunk appended; an empty chunk ends the stream; `{u32 size, u32 crc, compressed}`, `len >= 8`, `size <= 0x8000`, decompressed, the CRC of the result checked; written to file id 10, or deleted when `size == 0` |
//!
//! The file is the archive's fileId 10, `AuthMotd.ini` (UTF-16LE). Eden never
//! writes the archive: the driver keeps the copy in its own data folder
//! ([`MotdFile`]).
//!
//! - **Minimum valid input:** the 8-byte header with size 0 (a delete).
//! - **Maximum allocation:** [`MAX_STREAM`] bytes accumulated, then
//!   [`MAX_SIZE`] decompressed; a longer stream is refused and dropped.
//! - **Truncation, a bad length or CRC:** [`MotdError`], nothing kept.

/// The archive file the MOTD is (file id 10).
pub const MOTD_FILE_ID: u32 = 10;
/// The largest decompressed size the client accepts (`0x8000`).
pub const MAX_SIZE: usize = 0x8000;
/// Eden's bound on the accumulated stream: the header and a compressed
/// body no larger than twice the largest file. **Eden's**: the client grows
/// its array without a bound.
pub const MAX_STREAM: usize = 8 + 2 * MAX_SIZE;

/// The stream's outcome: the file's new contents, or its removal.
#[derive(Clone, PartialEq, Eq)]
pub enum MotdFile {
    /// Write fileId 10 with these bytes.
    Text(Vec<u8>),
    /// `size == 0`: delete it (file id 10).
    Delete,
}

impl std::fmt::Debug for MotdFile {
    /// The length only.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text(t) => write!(f, "MotdFile::Text({} bytes)", t.len()),
            Self::Delete => f.write_str("MotdFile::Delete"),
        }
    }
}

/// Why a finished stream was refused.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum MotdError {
    /// Fewer than the 8 header bytes.
    #[error("the MOTD stream is shorter than its 8-byte header")]
    Short,
    /// The header's size is above [`MAX_SIZE`].
    #[error("the MOTD's size {0} is above 0x8000")]
    TooLarge(u32),
    /// The stream grew past [`MAX_STREAM`].
    #[error("the MOTD stream is longer than {MAX_STREAM} bytes")]
    Overflow,
    /// The body would not decompress to the size.
    #[error("the MOTD would not decompress")]
    Corrupt,
    /// The CRC of the result is not the header's.
    #[error("the MOTD's CRC does not match")]
    Crc,
}

/// The chunks so far.
#[derive(Debug, Default)]
pub struct MotdStream {
    buf: Vec<u8>,
    overflow: bool,
}

impl MotdStream {
    /// One `AtoC 23` chunk: appended, or, empty, the end of the stream and
    /// its outcome (the buffer is cleared either way).
    pub fn push(&mut self, chunk: &[u8]) -> Option<Result<MotdFile, MotdError>> {
        if !chunk.is_empty() {
            if self.buf.len().saturating_add(chunk.len()) > MAX_STREAM {
                self.overflow = true;
                self.buf.clear();
            } else if !self.overflow {
                self.buf.extend_from_slice(chunk);
            }
            return None;
        }
        let buf = std::mem::take(&mut self.buf);
        if std::mem::take(&mut self.overflow) {
            return Some(Err(MotdError::Overflow));
        }
        Some(finish(&buf))
    }
}

/// The accumulated stream, checked and decompressed (module docs).
fn finish(buf: &[u8]) -> Result<MotdFile, MotdError> {
    let Some((&size, rest)) = buf.split_first_chunk::<4>() else {
        return Err(MotdError::Short);
    };
    let Some((&crc, body)) = rest.split_first_chunk::<4>() else {
        return Err(MotdError::Short);
    };
    let size = u32::from_le_bytes(size);
    let crc = u32::from_le_bytes(crc);
    let len = usize::try_from(size).map_err(|_| MotdError::TooLarge(size))?;
    if len > MAX_SIZE {
        return Err(MotdError::TooLarge(size));
    }
    if len == 0 {
        return Ok(MotdFile::Delete);
    }
    let text = eden_store::unpack_cmp(body, len).map_err(|_| MotdError::Corrupt)?;
    if crc32(&text) != crc {
        return Err(MotdError::Crc);
    }
    Ok(MotdFile::Text(text))
}

/// fileId 10 as the game data holds it (the retail client's own copy, read
/// only); `None` when it is absent or will not read.
pub fn archive_copy(source: &dyn eden_store::AssetSource) -> Option<Vec<u8>> {
    crate::geometry::fetch(source, MOTD_FILE_ID)
        .ok()
        .map(|bytes| bytes.to_vec())
}

/// CRC-32 (IEEE 802.3). Assumed to be the client's CRC: the archive's own
/// checksums are this one.
#[must_use]
pub fn crc32(bytes: &[u8]) -> u32 {
    crc32fast::hash(bytes)
}

#[cfg(test)]
mod tests {
    use super::{MAX_STREAM, MotdError, MotdFile, MotdStream, crc32};

    /// The standard check value, and the empty file's 0 (an install with
    /// no MOTD sends `CtoA 35 {0}`).
    #[test]
    fn crc32_is_the_ieee_one() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(&[]), 0);
    }

    /// Chunks accumulate until the empty one; size 0 deletes; a short or
    /// oversized header and an overlong stream are refused, and the stream
    /// starts over after each end.
    #[test]
    fn the_stream_ends_on_an_empty_chunk() {
        let mut s = MotdStream::default();
        assert_eq!(s.push(&[0, 0, 0, 0]), None);
        assert_eq!(s.push(&[9, 9, 9, 9]), None);
        assert_eq!(s.push(&[]), Some(Ok(MotdFile::Delete)));
        assert_eq!(s.push(&[1, 2, 3]), None);
        assert_eq!(s.push(&[]), Some(Err(MotdError::Short)));
        let mut big = 0x8001u32.to_le_bytes().to_vec();
        big.extend_from_slice(&[0; 4]);
        assert_eq!(s.push(&big), None);
        assert_eq!(s.push(&[]), Some(Err(MotdError::TooLarge(0x8001))));
        let chunk = vec![0u8; 4096];
        for _ in 0..=MAX_STREAM.checked_div(4096).unwrap() {
            let _ = s.push(&chunk);
        }
        assert_eq!(s.push(&[]), Some(Err(MotdError::Overflow)));
        assert_eq!(s.push(&[]), Some(Err(MotdError::Short)), "starts over");
    }

    /// A stored (uncompressed, equal lengths) body round-trips with its
    /// CRC; a wrong CRC is refused.
    #[test]
    fn a_stored_body_is_checked_by_its_crc() {
        let text = b"\xff\xfe;\x00".to_vec();
        let mut stream = u32::try_from(text.len()).unwrap().to_le_bytes().to_vec();
        stream.extend_from_slice(&crc32(&text).to_le_bytes());
        stream.extend_from_slice(&text);
        let mut s = MotdStream::default();
        assert_eq!(s.push(&stream), None);
        assert_eq!(s.push(&[]), Some(Ok(MotdFile::Text(text.clone()))));
        stream[4] ^= 1;
        assert_eq!(s.push(&stream), None);
        assert_eq!(s.push(&[]), Some(Err(MotdError::Crc)));
    }
}
