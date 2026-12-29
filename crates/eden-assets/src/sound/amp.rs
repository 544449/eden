//! The `AMP` trim header the client puts in front of small looped MP3s, and the
//! stream-or-decode rule that reads it.
//!
//! The client skips the 11 bytes before decoding. After a FULL decode, `head`
//! 16-bit sample values are dropped from the start and `tail` from the end.
//!
//! ```text
//! +0x00  u8[3]  'A' 'M' 'P'      three bytes, no NUL
//! +0x03  i32    head trim         unaligned, little-endian
//! +0x07  i32    tail trim         unaligned, little-endian
//! +0x0b  ...    MPEG audio frames
//! ```
//!
//! # The three parser questions
//!
//! - **Minimum valid input**: zero bytes. Every input is a valid sound file to
//!   the client: anything shorter than 11 bytes, or without the magic, is plain
//!   MP3 with zero trims.
//! - **Maximum allocation**: none. [`AmpFile::parse`] borrows the payload.
//! - **Truncation / unknown version / invalid offset**: there is no version and
//!   no offset. A header with the magic and fewer than 11 bytes is not a header
//!   (the client's own rule above). Negative trims are kept as read; the
//!   consumer clamps them, see [`AmpFile::trim_samples`].
//!
//! Eden's decoder reads the fields byte-wise, never through a `#[repr(C)]`
//! struct, because both `i32`s are unaligned.

/// The three magic bytes.
pub const AMP_MAGIC: [u8; 3] = *b"AMP";

/// Bytes the header occupies when present: the magic and two `i32`s.
pub const AMP_HEADER_LEN: usize = 11;

/// The stream decision's size gate: an asset
/// shorter than this is always decoded in full, never streamed.
pub const STREAM_MIN_BYTES: usize = 0x4_0001;

/// The looping flag (`0x10`) and the timed loop (`0x4000`): the two flag bits
/// the stream decision tests on a trimmed asset (`flags & 0x4010`).
pub const LOOP_FLAGS: u32 = 0x4010;

/// One sound asset as the client's MP3 path sees it: an optional trim pair and
/// the MPEG frames that follow it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AmpFile<'a> {
    /// 16-bit sample values dropped from the start of the decoded PCM.
    pub head: i32,
    /// 16-bit sample values dropped from the end of the decoded PCM.
    pub tail: i32,
    /// Whether the `AMP` header was present.
    pub has_header: bool,
    /// The MPEG frames: the whole input when there is no header, else the
    /// bytes after it.
    pub mpeg: &'a [u8],
}

impl<'a> AmpFile<'a> {
    /// Splits `bytes` into its trim pair and MPEG payload. Infallible: see
    /// the module docs, "Minimum valid input".
    #[must_use]
    pub fn parse(bytes: &'a [u8]) -> Self {
        let header = bytes.get(..AMP_HEADER_LEN);
        match header {
            Some([b'A', b'M', b'P', h0, h1, h2, h3, t0, t1, t2, t3]) => Self {
                head: i32::from_le_bytes([*h0, *h1, *h2, *h3]),
                tail: i32::from_le_bytes([*t0, *t1, *t2, *t3]),
                has_header: true,
                mpeg: bytes.get(AMP_HEADER_LEN..).unwrap_or_default(),
            },
            _ => Self {
                head: 0,
                tail: 0,
                has_header: false,
                mpeg: bytes,
            },
        }
    }

    /// Whether the asset carries a non-zero trim.
    #[must_use]
    pub const fn is_trimmed(&self) -> bool {
        self.head != 0 || self.tail != 0
    }

    /// The trims as counts of 16-bit sample values (`wBitsPerSample / 8`
    /// bytes each, so half a frame in stereo), clamped
    /// at zero.
    ///
    /// **Eden's clamp, not the client's**: the full decoder computes
    /// `count − (A + B) × 2` in unsigned arithmetic, so a negative or
    /// oversized trim would move a wrapped length. No retail asset has one
    /// (a 364-asset census has non-negative trims); Eden refuses to
    /// reproduce an out-of-bounds move.
    #[must_use]
    pub fn trim_samples(&self) -> (usize, usize) {
        let clamp = |v: i32| usize::try_from(v).unwrap_or(0);
        (clamp(self.head), clamp(self.tail))
    }
}

/// The client's stream decision `(bytes, size, flags)`. Small assets are decoded in full; a large one streams
/// unless it is trimmed and looping, because the stream path restarts the
/// decoder without the trims.
#[must_use]
pub fn should_stream(bytes: &[u8], flags: u32) -> bool {
    if bytes.len() < STREAM_MIN_BYTES {
        return false;
    }
    let file = AmpFile::parse(bytes);
    if !file.is_trimmed() {
        return true;
    }
    flags & LOOP_FLAGS == 0
}

/// Applies a trim pair to decoded interleaved PCM, the way the full decoder
/// does after a full decode: keep `len − (head + tail)` values starting at
/// `head`. A trim larger than the buffer leaves it empty.
pub fn apply_trims<T>(samples: &mut Vec<T>, head: usize, tail: usize) {
    let keep = samples.len().saturating_sub(head.saturating_add(tail));
    let start = head.min(samples.len());
    samples.drain(..start);
    samples.truncate(keep);
}
