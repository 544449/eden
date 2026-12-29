//! Eden's mutable asset container, which stands in for the legacy archive
//! layout, and a reader for that legacy archive.
//!
//! Knows nothing about textures, models, or any asset semantics: it stores
//! opaque byte payloads under stable logical identities.
//!
//! The [`crate::format`] module lists which parts are frozen and which may
//! change.
//!
//! ```text
//! eden.container/
//!   SUPERBLOCK          two fixed 512-byte slots, written alternately
//!   LOCK                writer exclusion
//!   heap/*.seg          segmented append-only blob heap; sealed = immutable
//!   index/*.idx,*.log   immutable generation snapshot + append-only deltas
//! ```
//!
//! # The three integrity checks, which are not one check
//!
//! Three checks, three layers, three byte sequences.
//! Two of the three live here, and **neither may ever be cited as discharging
//! the other, or the third**:
//!
//! | Check | Over which bytes | Detects | Remedy |
//! |---|---|---|---|
//! | CRC32, chained over the file id | the decompressed payload **as received** | corruption in transit | re-request, inside `eden-network`'s session |
//! | XXH3-128 content digest | the **uncompressed** payload | wrong asset, duplicate import | refuse the asset; commit nothing |
//! | XXH3-64 record checksum | the **stored** bytes on disk | bad disk, torn write, a sync client rewriting a segment | fail the read; `verify` and repair |
//!
//! **None of the three is a trust boundary against a hostile service.** The
//! wire CRC arrives from the same peer as the data, and XXH3 is explicitly not
//! cryptographic: the bootstrap path has no authenticated source at all.
//!
//! # Modules
//!
//! - [`legacy`] — the read-only retail archive reader. Separate on purpose:
//!   it must not share code paths with Eden's own container.
//! - [`crate::format`] — the on-disk encoding.
//! - [`container`] / [`writer`] — open, recover, read, verify; and the one
//!   writer with the four-step commit.
//! - [`ingest`] — the one direction that joins them: retail archive bytes in,
//!   Eden container out. Reads the archive, decodes, writes; never the reverse.
//! - [`check`] — every record read back, the damaged ones named.
//! - [`offset`] — [`ContainerOffset`], the 4 GiB ceiling's mitigation.
//! - [`location`] — where the container lives.
//! - [`sweep`] — the keep window: removing the index generations a
//!   checkpoint superseded, so `index/` does not grow by a pair per
//!   checkpoint forever. The window is counted in **generations**, not
//!   seconds; there is no grace period and no clock.

/// `eden-container` is 64-bit-only, and a compile error is the
/// right failure.
///
/// The alternative — `u64 -> usize` narrowing at every read call site on a
/// 32-bit target — is the 4 GiB failure mode with extra steps, reintroduced at
/// the exact boundary the `ContainerOffset` newtype exists to guard.
const _: () = assert!(usize::BITS >= 64, "eden-container requires a 64-bit target");

pub mod check;
pub mod container;
pub mod error;
pub mod format;
pub mod ingest;
pub mod io;
pub mod legacy;
pub mod location;
pub mod offset;
pub mod sweep;
// The client's decompressor on one buffer.
pub mod unpack;
pub mod writer;

pub use check::CheckReport;
pub use container::{Container, ContainerOptions, Recovery, VerifyReport};
pub use error::{ContainerError, FormatError, SlotRejection};
pub use format::codec::Codec;
pub use format::record::MAX_STORED_BYTES;
pub use ingest::{
    CollisionPolicy, IngestError, IngestOptions, IngestReport, IngestWatch, NoWatch,
    ingest_legacy_archive, ingest_legacy_archive_watched,
};
pub use location::resolve as resolve_container_path;
pub use offset::{ContainerOffset, OffsetTooLarge};
pub use sweep::Swept;
pub use unpack::{MAX_UNPACKED, UnpackError, unpack_cmp};
pub use writer::ContainerWriter;
