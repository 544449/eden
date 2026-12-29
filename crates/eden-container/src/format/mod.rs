//! Eden's own on-disk container format.
//!
//! This module is the encoding; [`crate::container`] is the
//! protocol that writes and reads it.
//!
//! ```text
//! eden.container/
//!   SUPERBLOCK          two fixed 512-byte slots, written alternately
//!   LOCK                writer exclusion; holds pid
//!   heap/
//!     0000000001.seg    sealed, immutable
//!     0000000002.seg    open -- appended to by the writer, never mmapped
//!   index/
//!     00000042.idx      immutable snapshot of the whole id -> location map
//!     00000042.log      append-only deltas applied on top of 00000042.idx
//! ```
//!
//! # What is frozen and what is not
//!
//! Frozen, and a change to any of these is a format change: the directory
//! shape and the immutability of sealed segments; the dual superblock as the commit point; the commit *ordering*; the record header's
//! field set; the index entry's **32-byte stride**; the closed codec set; every
//! on-disk byte position being `u64`; and the version check happening before
//! anything else is read.
//!
//! Free to change, and chosen here:
//! **the exact byte offsets, field order and endianness** inside each
//! structure, the segment size, the log checkpoint threshold. Everything here
//! is little-endian, matching the retail client and the archive.
//!
//! # Filenames are never keys
//!
//! every generated name here is ASCII from `[0-9A-Za-z._]`, no two names
//! in one directory are equal after `to_ascii_lowercase`, and **no filename is
//! derived from asset content, an in-dat path, or any decoded game string**.
//! Segment and index files are zero-padded decimal ids and nothing else. That
//! is what stops a case-only or NFC/NFD-only difference from carrying
//! information on a Mac.

pub mod codec;
pub mod index;
pub mod log;
/// The container's LZ4 encoder. Private: `codec` is the only caller, and the
/// module is vendored code (see its provenance note), not part of this crate's
/// surface.
mod lz4hc;
pub mod record;
pub mod segment;
pub mod superblock;

/// The container format major version this build writes and reads.
///
/// There is no backward-compatibility obligation before the container format ships.
pub const FORMAT_VERSION: u32 = 1;

/// A fixed-size little-endian byte writer.
///
/// Exists so the structure serialisers contain no indexing and no arithmetic
/// on a running offset — `clippy::indexing_slicing` and
/// `arithmetic_side_effects` are workspace lints, and hand-rolling
/// `buf[pos..pos + 4]` in five serialisers is exactly the shape they exist to
/// catch. Writing past the end sets an overflow flag rather than panicking;
/// [`Writer::is_full`] is how a caller confirms its layout is exact.
pub(crate) struct Writer<'a> {
    buf: &'a mut [u8],
    pos: usize,
    overflow: bool,
}

impl<'a> Writer<'a> {
    pub(crate) fn new(buf: &'a mut [u8]) -> Self {
        Self {
            buf,
            pos: 0,
            overflow: false,
        }
    }

    pub(crate) fn bytes(&mut self, src: &[u8]) {
        let remaining = self.buf.len().saturating_sub(self.pos);
        if src.len() > remaining {
            self.overflow = true;
            return;
        }
        let (_, rest) = self.buf.split_at_mut(self.pos);
        let (dst, _) = rest.split_at_mut(src.len());
        dst.copy_from_slice(src);
        self.pos = self.pos.saturating_add(src.len());
    }

    pub(crate) fn u8(&mut self, v: u8) {
        self.bytes(&v.to_le_bytes());
    }

    pub(crate) fn u16(&mut self, v: u16) {
        self.bytes(&v.to_le_bytes());
    }

    pub(crate) fn u32(&mut self, v: u32) {
        self.bytes(&v.to_le_bytes());
    }

    pub(crate) fn u64(&mut self, v: u64) {
        self.bytes(&v.to_le_bytes());
    }

    /// Bytes written so far.
    pub(crate) const fn position(&self) -> usize {
        self.pos
    }

    /// Whether every byte of the destination was written and nothing
    /// overflowed.
    ///
    /// Test-only: it exists so each serialiser's layout can be asserted
    /// exact. Production code does not branch on it — a serialiser writing a
    /// fixed-size array either fills it or is a bug the tests catch, and a
    /// runtime check there would be an untested error path guarding an
    /// impossible case.
    #[cfg(test)]
    pub(crate) const fn is_full(&self) -> bool {
        self.pos == self.buf.len() && !self.overflow
    }
}

/// XXH3-64 over `bytes`. The container's corruption check — **explicitly not
/// cryptographic**, never tamper-evidence.
#[must_use]
pub fn hash64(bytes: &[u8]) -> u64 {
    xxhash_rust::xxh3::xxh3_64(bytes)
}

/// XXH3-128 over `bytes`, little-endian, as the content
/// digest and import dedup key. Also not cryptographic.
#[must_use]
pub fn digest128(bytes: &[u8]) -> [u8; 16] {
    xxhash_rust::xxh3::xxh3_128(bytes).to_le_bytes()
}

#[cfg(test)]
mod tests {
    use super::Writer;

    #[test]
    fn writer_fills_exactly_and_reports_it() {
        let mut buf = [0u8; 8];
        let mut w = Writer::new(&mut buf);
        w.u32(0x0403_0201);
        w.u16(0x0605);
        w.u8(7);
        w.u8(8);
        assert!(w.is_full());
        assert_eq!(w.position(), 8);
        assert_eq!(buf, [1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn writer_sets_overflow_instead_of_panicking() {
        let mut buf = [0u8; 4];
        let mut w = Writer::new(&mut buf);
        w.u64(u64::MAX);
        assert!(!w.is_full(), "an overflowing write must not report full");
        assert_eq!(w.position(), 0, "an overflowing write writes nothing");
        assert_eq!(buf, [0; 4], "and leaves the destination untouched");
    }

    #[test]
    fn writer_short_of_full_is_not_full() {
        let mut buf = [0u8; 8];
        let mut w = Writer::new(&mut buf);
        w.u32(1);
        assert!(!w.is_full());
    }
}
