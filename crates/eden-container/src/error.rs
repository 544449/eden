//! Structured errors for Eden's own container.
//!
//! Two types, and the split is load-bearing rather than tidy:
//!
//! - [`FormatError`] is everything that can be wrong about *bytes*: a bad
//!   magic, an unknown version, a checksum that does not match, a codec value
//!   that is not in the closed codec set. It carries no [`io::Error`], so
//!   it is `PartialEq` and a test can assert on the exact variant rather than
//!   on a formatted string.
//! - [`ContainerError`] is what crosses this crate's boundary. It wraps
//!   `FormatError`, and every I/O failure it carries is tagged with the
//!   operation and the path that produced it.
//!
//! **No variant carries a bare [`io::Error`]**: the frame that still knows the path,
//! the operation and the byte count is the one that must classify, because
//! twenty frames up none of that exists.
//!
//! Every variant names the offending value; nothing is folded into a
//! formatted string (the rationale for
//! [`eden_core::CursorError`], applied at this layer too).
//!
//! # Not yet wired to `Classify`
//!
//! `eden_core::error::Classify` wants a stable `EDEN-NNNN` code per cause, and
//! that registry is a single flat table (*one
//! cause, one code, forever*). Minting codes here would fork it. The legacy
//! reader made the same call for the same reason (`legacy::LegacyError`); both
//! are wired when the registry has an entry to point at.

use crate::offset::OffsetTooLarge;
use eden_core::{AssetId, CursorError};
use std::io;
use std::path::PathBuf;

/// Something is wrong with the bytes.
///
/// Allocation-free apart from the paths callers attach one layer up: every
/// variant here is plain scalars, so a validation-heavy loop can return one
/// per entry without a heap touch.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum FormatError {
    /// A read through the bounded cursor failed: truncation, a bad window, an
    /// implausible count, or a mismatched tag.
    #[error(transparent)]
    Cursor(#[from] CursorError),

    /// A structure's 8-byte magic is not what this format uses.
    #[error("bad {structure} magic: expected {expected:02x?}, found {found:02x?}")]
    BadMagic {
        /// Which structure was being read: `"superblock"`, `"segment"`, ...
        structure: &'static str,
        /// The magic this format requires.
        expected: [u8; 8],
        /// The magic actually present.
        found: [u8; 8],
    },

    /// The container's major format version is not one this build reads.
    ///
    /// An unknown major version is refused **at open, in
    /// full** — never partially read, never best-effort. That refusal is what
    /// makes the index entry's reserved bytes sound rather than a liability.
    #[error("unsupported container format version {found}; this build reads {supported}")]
    UnsupportedVersion {
        /// The major version on disk.
        found: u32,
        /// The major version this build understands.
        supported: u32,
    },

    /// Both superblock slots failed their checksum, so no generation is
    /// authoritative and the container cannot be opened.
    ///
    /// The dual superblock's correctness rests on *at least one slot is
    /// intact*. This variant is that assumption failing, which means
    /// something outside the commit protocol wrote the file.
    #[error("both superblock slots are corrupt: slot 0 {slot0}, slot 1 {slot1}")]
    NoValidSuperblock {
        /// Why slot 0 was rejected.
        slot0: SlotRejection,
        /// Why slot 1 was rejected.
        slot1: SlotRejection,
    },

    /// A stored XXH3-64 does not match what was recomputed.
    #[error("{structure} checksum mismatch: stored {stored:#018x}, computed {computed:#018x}")]
    ChecksumMismatch {
        /// Which structure the checksum covers.
        structure: &'static str,
        /// The value recorded on disk.
        stored: u64,
        /// The value actually computed over the bytes read.
        computed: u64,
    },

    /// A record's XXH3-128 content digest does not match its decompressed
    /// payload.
    ///
    /// A *different* check from [`Self::ChecksumMismatch`] and never a
    /// substitute for it: the read path has three checks over three
    /// different byte sequences, and **no layer may cite another's as
    /// discharging its own**. This one is over the *uncompressed* payload and
    /// detects a wrong asset; the XXH3-64 is over the *stored* bytes and
    /// detects a bad disk.
    #[error("content digest mismatch for {id}: stored {stored:02x?}, computed {computed:02x?}")]
    ContentDigestMismatch {
        /// The asset whose payload disagreed with its digest.
        id: AssetId,
        /// The XXH3-128 recorded in the record header.
        stored: [u8; 16],
        /// The XXH3-128 actually computed over the decompressed payload.
        computed: [u8; 16],
    },

    /// A codec discriminant outside the closed set `{0, 1}`.
    ///
    /// Includes `2`, which is the **forbidden** retail variant. It gets no
    /// distinct message: a container claiming it is malformed, not from a
    /// later version.
    #[error("unknown codec {0}; the set is closed at 0 (None) and 1 (Lz4Block)")]
    UnknownCodec(u8),

    /// A `Codec::None` record's stored length does not equal its plain
    /// length.
    #[error("stored length {found} does not match the destination's {expected}")]
    StoredLengthMismatch {
        /// Bytes the destination holds, from the index.
        expected: usize,
        /// Bytes actually stored.
        found: usize,
    },

    /// The LZ4 stream is malformed, or decoded to a length other than the one
    /// the index declared.
    ///
    /// One variant for both because the remedy is identical — fail the read
    /// as `Integrity`, then `verify` and repair — and the distinction is not
    /// actionable by anyone.
    #[error("lz4 decompression failed or produced the wrong length")]
    DecompressionFailed,

    /// A record header's fields disagree with the index entry that pointed at
    /// it.
    ///
    /// The duplication is deliberate — it is what makes a lost index
    /// rebuildable by linear scan — so a disagreement is a real signal and
    /// never something to paper over by preferring one side.
    #[error("record at {offset:#x} disagrees with the index on {field}")]
    RecordIndexDisagreement {
        /// Byte offset of the record header within its segment.
        offset: u64,
        /// Which field disagreed: `"id"`, `"stored_len"`, `"codec"`, ...
        field: &'static str,
    },

    /// An index entry's reserved bytes are non-zero.
    ///
    /// **The reserved bytes are validated, not
    /// merely ignored.** Without this the version gate protects an old reader
    /// from a new writer and nothing protects a reader from a *same-version*
    /// writer that populated the field.
    #[error("index entry {index} has non-zero reserved bytes {reserved:02x?}")]
    ReservedBytesNotZero {
        /// Position of the offending entry in the index array.
        index: u32,
        /// The bytes that should have been zero.
        reserved: [u8; 2],
    },

    /// The index is not sorted ascending by `AssetId`, or holds a duplicate.
    ///
    /// The binary search is defined on that order, so an unsorted index does
    /// not fail loudly — it returns the wrong asset.
    #[error("index is not strictly ascending by asset id at entry {index}")]
    IndexNotSorted {
        /// Position of the first entry that broke the order.
        index: u32,
    },

    /// A record or index entry points outside the segment it names.
    #[error(
        "{what} at {offset:#x} length {len} exceeds segment {segment} ({segment_len:#x} bytes)"
    )]
    OutOfBounds {
        /// What was being placed: `"record header"`, `"payload"`.
        what: &'static str,
        /// The declared start offset.
        offset: u64,
        /// The declared length.
        len: u64,
        /// The segment the offset was checked against.
        segment: u32,
        /// The segment file's actual length.
        segment_len: u64,
    },

    /// An index entry names a segment that is not in the superblock's live
    /// set.
    #[error("index references segment {segment}, which is not live")]
    UnknownSegment {
        /// The segment id that was referenced.
        segment: u32,
    },

    /// A declared payload length is at or above `MAX_ASSET_BYTES`.
    ///
    /// `eden-network` is the layer that validates the
    /// attacker-controlled wire length, and no layer above may be the *first*
    /// to check it. This is the container bounding it again against **its
    /// own** ceiling, which is a different constant with a different
    /// justification that happens to hold the same value today
    /// Deduplicating them would move the protocol's
    /// bound into storage's keeping.
    #[error("declared size {declared} is at or above the container ceiling {limit}")]
    DeclaredSizeExceedsLimit {
        /// The length read from the container.
        declared: u64,
        /// `MAX_STORED_BYTES`.
        limit: u64,
    },

    /// The superblock's live-segment list is longer than a slot can hold.
    #[error("{count} live segments exceeds the {limit} a superblock slot holds")]
    TooManySegments {
        /// The count that did not fit.
        count: usize,
        /// What a slot holds.
        limit: usize,
    },
}

/// Why one superblock slot was not usable.
///
/// Carried by [`FormatError::NoValidSuperblock`] and recorded in the recovery
/// path, because "which slot was chosen and why was the other rejected" is the
/// first question a post-mortem asks.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SlotRejection {
    /// Fewer than 512 bytes were present at the slot's position.
    #[error("truncated")]
    Truncated,
    /// The slot's magic is not the superblock magic.
    #[error("bad magic")]
    BadMagic,
    /// The slot's XXH3-64 does not match its own bytes — a torn write, which
    /// is the case the dual superblock exists to survive.
    #[error("checksum mismatch")]
    ChecksumMismatch,
    /// The slot's major version is not one this build reads.
    #[error("unsupported version")]
    UnsupportedVersion,
}

/// Everything that can go wrong opening, reading or writing a container.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ContainerError {
    /// The bytes are malformed or inconsistent.
    #[error(transparent)]
    Format(#[from] FormatError),

    /// A container offset would not fit the machine's `usize`.
    #[error(transparent)]
    Offset(#[from] OffsetTooLarge),

    /// No live index entry binds this id.
    #[error("asset {0} is not in this container")]
    NotFound(AssetId),

    /// Another process, or another `ContainerWriter` in this one, holds the
    /// writer lock.
    ///
    /// `LOCK` is **never broken automatically**.
    /// `eden-cli container unlock --force` exists and requires a human, because
    /// a lock that a program can break is not a lock.
    #[error("container at {path} is locked for writing by pid {pid:?}")]
    WriterLocked {
        /// The container root.
        path: PathBuf,
        /// The pid recorded in `LOCK`, if it could be read.
        pid: Option<u32>,
    },

    /// The container is on storage that takes no writes, so it has no writer
    /// and never will this run: the **read-only role** (`EDEN-4504` is the
    /// launcher's state for it).
    ///
    /// **Distinct from [`Self::WriterLocked`], and that is the point of it.**
    /// A lock clears when its holder exits, so a guest retries; a
    /// write-protected volume never clears, so a retry loop against it would
    /// run forever. Readers are unaffected: [`crate::Container::open`] writes
    /// nothing, and every read works as on any other volume.
    ///
    /// Raised by [`crate::Container::open_writer`] **before** it touches
    /// `LOCK` or takes this process's writer flag, from the create+delete
    /// probe [`crate::Container::is_read_only`] makes on the container
    /// directory. Not from the error a write returns: on Windows a deny-write
    /// ACL reads as `PermissionDenied`, which the lock path maps to
    /// `WriterLocked` (`writer.rs`, `open_exclusive`'s caller).
    #[error("container at {path} is on read-only storage: it is read, never written")]
    ReadOnly {
        /// The container root.
        path: PathBuf,
    },

    /// The published generation kept advancing while a reader tried to open
    /// the files it named, so the read never caught up.
    ///
    /// **This is a liveness failure, not corruption, and separating the two is
    /// the point of having it.** The reader
    /// retries only when a re-read of the superblock shows the generation
    /// *advanced* — which means a concurrent checkpoint explains the missing
    /// file. If the generation had not moved, the file is genuinely gone and
    /// the reader says so at once with [`ContainerError::Io`]. Reaching this
    /// variant instead means the writer checkpointed faster than a read
    /// completes, every time, which is a pathological writer rather than a
    /// broken container: the same container opens if the writer pauses.
    #[error(
        "the index generation advanced {attempts} times while opening; the writer is checkpointing faster than a read completes"
    )]
    GenerationChurn {
        /// How many attempts were made before giving up.
        attempts: u32,
    },

    /// A required environment variable is absent or empty.
    ///
    /// If the platform's data-directory variable is missing,
    /// **that is an error naming the variable** — never a guessed path and
    /// never the working directory. A container silently created in `.` is how
    /// a user ends up with two.
    #[error("environment variable {name} is unset or empty, and {reason}")]
    Environment {
        /// The variable that was consulted.
        name: &'static str,
        /// Why no fallback is acceptable here.
        reason: &'static str,
    },

    /// A container path was refused outright rather than warned about.
    ///
    /// Refusal is distinct from warning: a path with an
    /// `AppTranslocation` component, or inside a `.app` bundle, is refused on
    /// **every** route including an explicit `--container` flag, because it is
    /// never what anyone intended and the failure is silent data loss. A path
    /// under `~/Documents` gets a `warn!` and is *not* refused.
    #[error("container location {path} is refused: {reason}")]
    RefusedLocation {
        /// The path that was refused.
        path: PathBuf,
        /// Why it can never be a container root.
        reason: &'static str,
    },

    /// An I/O operation failed, tagged with what was being attempted and on
    /// which file.
    #[error("{op} failed for {path}")]
    Io {
        /// What was being attempted, e.g. `"append record"`.
        op: &'static str,
        /// The file it was attempted on.
        path: PathBuf,
        /// The underlying failure.
        #[source]
        source: io::Error,
    },
}

impl ContainerError {
    /// Wraps an [`io::Error`] with the operation and path that produced it.
    pub(crate) fn io(op: &'static str, path: impl Into<PathBuf>, source: io::Error) -> Self {
        Self::Io {
            op,
            path: path.into(),
            source,
        }
    }
}

impl From<CursorError> for ContainerError {
    fn from(err: CursorError) -> Self {
        Self::Format(FormatError::Cursor(err))
    }
}

#[cfg(test)]
mod tests {
    use super::{ContainerError, FormatError, SlotRejection};

    #[test]
    fn an_unknown_codec_renders_the_closed_set() {
        assert_eq!(
            FormatError::UnknownCodec(2).to_string(),
            "unknown codec 2; the set is closed at 0 (None) and 1 (Lz4Block)"
        );
    }

    #[test]
    fn no_valid_superblock_names_both_slots_reasons() {
        let err = FormatError::NoValidSuperblock {
            slot0: SlotRejection::ChecksumMismatch,
            slot1: SlotRejection::Truncated,
        };
        assert_eq!(
            err.to_string(),
            "both superblock slots are corrupt: slot 0 checksum mismatch, slot 1 truncated"
        );
    }

    #[test]
    fn io_errors_carry_the_operation_and_the_path() {
        let err = ContainerError::io(
            "append record",
            "C:/tmp/eden.container/heap/0000000001.seg",
            std::io::Error::from(std::io::ErrorKind::PermissionDenied),
        );
        assert_eq!(
            err.to_string(),
            "append record failed for C:/tmp/eden.container/heap/0000000001.seg"
        );
    }
}
