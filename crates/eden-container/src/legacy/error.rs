//! Structured errors for the legacy archive reader.
//!
//! Every variant names the offending value; nothing is folded into a
//! formatted string (the rationale for
//! [`eden_core::CursorError`], applied at this layer too). `eden-container`
//! has no diagnostics vocabulary of its own yet — `Classify`
//! (`eden_core::error`) has no concrete consumer yet —
//! so this type stands alone; wiring it into `eden_core::error::Classify` is
//! for the container format or wherever the first consumer needs it.

use eden_core::CursorError;
use std::io;

/// Everything that can go wrong opening or reading a legacy archive.
///
/// No variant carries a bare [`io::Error`]: every I/O failure is wrapped with
/// the operation that produced it.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LegacyError {
    /// A read through the bounded cursor failed: truncation, a bad window, an
    /// implausible count, or a mismatched tag. Produced by `header.rs`,
    /// `mft.rs` and `directory.rs` alike — the message carries no structure
    /// name, since [`CursorError`] itself does not know which one was being
    /// parsed.
    #[error(transparent)]
    Cursor(#[from] CursorError),

    /// The header magic is not in the program id's `+ 0x1a4e4132` family.

    #[error("bad archive magic {0:#010x}: not in the program id family")]
    BadMagic(u32),

    /// `headerSize < 0x20`.
    #[error("header size {0:#x} is smaller than the minimum 0x20")]
    HeaderTooSmall(u32),

    /// `blockSize` is zero, not a power of two, or exceeds `0x10000`.

    #[error("block size {0:#x} is not a power of two in 1..=0x10000")]
    BadBlockSize(u32),

    /// The header's stored CRC-32 (bytes `0x00..0x0C`) does not match what
    /// was read.
    #[error("header crc mismatch: stored {stored:#010x}, computed {computed:#010x}")]
    HeaderCrcMismatch {
        /// CRC-32 recorded in the header.
        stored: u32,
        /// CRC-32 actually computed over the header prefix.
        computed: u32,
    },

    /// `mftOffset + mftSize` overflows or falls outside the file.
    #[error("mft at offset {offset:#x} size {size:#x} exceeds file length {file_len:#x}")]
    MftOutOfBounds {
        /// Declared MFT start offset.
        offset: u64,
        /// Declared MFT size.
        size: u32,
        /// Actual file length.
        file_len: u64,
    },

    /// The MFT header record (entry 0) does not begin with `Mft\x1a`.
    #[error("mft header record does not start with the \"Mft\\x1a\" tag")]
    BadMftMagic,

    /// `entryCount` is `0`, so there is no room for the header record itself.
    #[error("mft entryCount {0} leaves no room for the header record")]
    MftEntryCountZero(u32),

    /// `(entryCount - 1) * 24` does not fit in what remains of the MFT
    /// buffer after the header record.
    #[error("mft entryCount {count} does not fit the mft buffer ({mft_size:#x} bytes)")]
    BadMftEntryCount {
        /// The declared entry count.
        count: u32,
        /// The MFT buffer size the count was checked against.
        mft_size: u32,
    },

    /// One of the reserved system slots (1 = header, 2 = directory, 3 = the
    /// MFT itself) is missing from the parsed entry array.

    #[error("mft is missing reserved system entry {0}")]
    MissingSystemEntry(u32),

    /// The directory's declared size is not a multiple of 8.
    #[error("directory size {0:#x} is not a multiple of 8")]
    DirSizeNotMultipleOf8(u32),

    /// `dirOffset + dirSize` overflows or falls outside the file.
    #[error("directory at offset {offset:#x} size {size:#x} exceeds file length {file_len:#x}")]
    DirOutOfBounds {
        /// Declared directory start offset.
        offset: u64,
        /// Declared directory size.
        size: u32,
        /// Actual file length.
        file_len: u64,
    },

    /// The directory's CRC-32 does not match the MFT entry's stored CRC.
    #[error("directory crc mismatch: stored {stored:#010x}, computed {computed:#010x}")]
    DirCrcMismatch {
        /// CRC-32 recorded in the directory's MFT entry.
        stored: u32,
        /// CRC-32 actually computed over the directory bytes.
        computed: u32,
    },

    /// The directory would need a hash table with more buckets than fit in
    /// `u32`. Unreachable for any directory that fits in a real file, kept as
    /// a `Result` rather than a panic because `next_power_of_two` on the raw
    /// record count *can* overflow for a pathological input.
    #[error("directory has too many live records ({0}) to build a hash table")]
    HashTableTooLarge(usize),

    /// Defensive invariant check on a computed bucket mask: a valid mask is
    /// always `2^n - 1`. Exercised directly by a unit test; unreachable via
    /// the normal build path, whose mask is always `next_power_of_two() - 1`.
    #[error("computed bucket mask {0:#x} is not of the form 2^n - 1")]
    InvalidBucketMask(u32),

    /// An MFT entry's `alloc.offset + alloc.size` overflows or falls outside
    /// the file.
    #[error(
        "mft entry {mft_index} allocation at offset {offset:#x} size {size} exceeds file length {file_len:#x}"
    )]
    EntryOutOfBounds {
        /// The MFT slot.
        mft_index: u32,
        /// Declared payload offset.
        offset: u64,
        /// Declared payload size.
        size: u32,
        /// Actual file length.
        file_len: u64,
    },

    /// An MFT entry declares an extent at or above the largest one this reader
    /// reads. Refused before anything is allocated or read.
    #[error("mft entry {mft_index} declares a {size}-byte extent; the limit is {limit}")]
    EntryTooLarge {
        /// The MFT slot.
        mft_index: u32,
        /// Declared payload size.
        size: u32,
        /// The exclusive limit.
        limit: u64,
    },

    /// A payload's CRC-32 does not match the MFT entry's stored CRC.
    #[error(
        "payload crc mismatch at mft index {mft_index}: stored {stored:#010x}, computed {computed:#010x}"
    )]
    PayloadCrcMismatch {
        /// The MFT slot the payload was read from.
        mft_index: u32,
        /// CRC-32 recorded in the MFT entry.
        stored: u32,
        /// CRC-32 actually computed over the bytes read.
        computed: u32,
    },

    /// The MFT entry's compression selector is neither `0` (stored) nor `8`
    /// (compressed).
    #[error("unknown compression method {0}")]
    UnknownCompression(u16),

    /// No live directory record maps this `fileId` to any MFT slot.
    #[error("file id {0} not found in the directory")]
    FileNotFound(u32),

    /// A compressed extent declared a decoded length at or above the ceiling.
    ///
    /// The length is the extent's own trailing `u32` — a field of an untrusted
    /// file — so it is checked **before** it sizes an allocation.
    #[error(
        "file id {file_id}: declared decoded length {declared} is at or above the {limit} ceiling"
    )]
    PlainTooLarge {
        /// The file whose extent declared it.
        file_id: u32,
        /// The declared decoded length.
        declared: u32,
        /// The ceiling it met or exceeded.
        limit: u64,
    },

    /// A compressed extent would not decode.
    ///
    /// `reason` is a `&'static str` rather than the codec's error: the codec's
    /// message names offsets inside a payload this layer does not own, and
    /// nothing above can act on the difference.
    #[error("file id {file_id}: {reason}")]
    Decompress {
        /// The file whose extent failed.
        file_id: u32,
        /// Which of the two ways it failed.
        reason: &'static str,
    },

    /// A slot-keyed read named an MFT index outside the parsed entry array.
    ///
    /// Slot-shaped rather than reusing [`Self::FileNotFound`]: a slot-keyed
    /// read has no file id, and inventing one to fit the enum would report a
    /// file that does not exist.
    #[error("mft slot {mft_index} is outside the archive's {slots} parsed slots")]
    SlotOutOfRange {
        /// The slot that was asked for.
        mft_index: u32,
        /// How many slots the MFT actually holds.
        slots: u32,
    },

    /// A slot-keyed read named a slot that holds no live entry — either slot
    /// 0 (the MFT header record, never a real entry) or a free slot whose
    /// `FLAG_ENTRY_USED` is clear.
    #[error("mft slot {mft_index} holds no live entry")]
    SlotNotUsed {
        /// The slot that was asked for.
        mft_index: u32,
    },

    /// A slot-keyed read hit a compressed extent declaring a decoded length at
    /// or above the ceiling. The slot-shaped twin of [`Self::PlainTooLarge`].
    #[error(
        "mft slot {mft_index}: declared decoded length {declared} is at or above the {limit} ceiling"
    )]
    SlotPlainTooLarge {
        /// The slot whose extent declared it.
        mft_index: u32,
        /// The declared decoded length.
        declared: u32,
        /// The ceiling it met or exceeded.
        limit: u64,
    },

    /// A slot-keyed read hit an extent that would not decode. The slot-shaped
    /// twin of [`Self::Decompress`].
    #[error("mft slot {mft_index}: {reason}")]
    SlotDecompress {
        /// The slot whose extent failed.
        mft_index: u32,
        /// Which of the two ways it failed.
        reason: &'static str,
    },

    /// The `fileId` resolves, but no entry in its stream chain carries the
    /// requested `streamIndex`.
    #[error("stream {stream} not found for file id {file_id}")]
    StreamNotFound {
        /// The file that was found.
        file_id: u32,
        /// The stream index that was not.
        stream: u16,
    },

    /// Walking a stream chain via `nextMftIndex` revisited a slot already
    /// seen. A well-formed chain always terminates at `nextMftIndex == 0`
    /// within at most one hop per MFT entry; this bound was exceeded, which
    /// is only possible if the chain cycles.
    #[error("stream chain starting at mft index {start} loops (file id {file_id})")]
    ChainLoop {
        /// The file whose chain was being walked.
        file_id: u32,
        /// The head slot the walk started from.
        start: u32,
    },

    /// A stream chain link (`nextMftIndex`) pointed at a slot outside the
    /// parsed MFT entry array.
    #[error("stream chain for file id {file_id} links to out-of-range mft index {mft_index}")]
    ChainIndexOutOfRange {
        /// The file whose chain was being walked.
        file_id: u32,
        /// The out-of-range slot the chain pointed to.
        mft_index: u32,
    },

    /// `key` named a [`eden_core::SourceKey`] variant this legacy reader does
    /// not support. Unreachable today — [`eden_core::SourceKey`] has exactly
    /// one variant, `Archive` — but the type is `#[non_exhaustive]`, so matching
    /// it requires a wildcard arm, and that arm must return a `Result`
    /// rather than panic.
    #[error("unsupported source key variant")]
    UnsupportedSourceKey,

    /// An I/O operation on the underlying reader failed. Wrapped with the
    /// operation that was attempted so the failure is never a bare
    /// [`io::Error`] crossing this crate's boundary.
    #[error("{op} failed")]
    Io {
        /// What was being attempted, e.g. `"seek to mft"`.
        op: &'static str,
        /// The underlying I/O failure.
        #[source]
        source: io::Error,
    },
}

impl LegacyError {
    /// Wraps an [`io::Error`] with the operation that produced it.
    pub(crate) fn io(op: &'static str, source: io::Error) -> Self {
        Self::Io { op, source }
    }
}
