//! Read-only reader for the legacy archive container.
//!
//! The archive's MFT and hash-bucket structures and its asset identity, and
//! nothing more: it does not write, does not decompress, and shares no code
//! path with Eden's own container.
//!
//! The struct layouts here (the 32-byte header, the 24-byte MFT entry, the 8-byte directory record,
//! the flag bits) are the client's. The hash-bucket index (`legacy::directory::DirIndex`)
//! reimplements the client's directory *lookup semantics* (`bucket = fileId & mask`, exact
//! compare) in safe Rust; its representation (`Vec` of buckets) is Eden's own.
//!
//! Key type: [`eden_core::SourceKey::Archive`] throughout. Nothing here allocates
//! an [`eden_core::AssetId`] — that allocation is Eden's own container's job.
//!
//! # The five parser questions
//!
//! Answered in detail on [`archive::LegacyArchive`]'s own doc comment, which
//! is where each answer is actually enforced. Summary:
//!
//! 1. **Minimum valid input:** a 32-byte header pointing at a 24-byte MFT
//!    containing only its own header record.
//! 2. **Maximum allocation:** every buffer this module sizes from an
//!    input-derived count is bounded against a byte length already known to
//!    be real (the file length, or a buffer already read) before it
//!    allocates — never against another attacker-controlled field.
//! 3. **Truncation:** [`eden_core::CursorErrorKind::Truncated`] for any
//!    fixed-size field; [`error::LegacyError::Io`] for a short real file.
//! 4. **Unknown version:** the format has no version field; only `headerSize >=
//!    0x20` is checked, and nothing past offset `0x20` is interpreted.
//! 5. **Invalid offset:** every offset (`mftOffset`, the directory's and
//!    every stream's `alloc.offset`) is checked with `checked_add` against
//!    the real file length before any seek; every MFT/array lookup goes
//!    through `Vec::get`, never `[]`.
//!
//! # What this module does not do
//!
//! - **Decompression.** [`archive::RawStream`] carries still-compressed (or
//!   stored) bytes and the compression selector; decoding them is a
//!   different task.
//! - **Writing.** The archive is opened read-only; nothing here mutates the
//!   MFT, the directory, or the underlying file.
//! - **Allocating asset identity.** See the key-type note above.

mod archive;
mod checksum;
mod directory;
mod error;
mod header;
mod mft;
// One small file written / deleted the client's way.
pub mod write;

pub use archive::{
    Compression, LegacyArchive, MAX_EXTENT_BYTES, MAX_PLAIN_BYTES, RawStream, Stats,
    StructuralSlots, split_plain_size_trailer,
};
pub use directory::DirectoryRecord;
pub use error::LegacyError;
pub use header::ArchiveHeader;
pub use mft::{FLAG_ENTRY_USED, FLAG_FIRST_STREAM, MftEntry};
