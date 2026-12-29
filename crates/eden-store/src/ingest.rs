//! Provisioning from a local retail archive, as a third route beside the
//! container and the file service.
//!
//! [`ingest_legacy_archive`] is **one delegation and no logic**. The walk, the
//! decode and the writes all happen inside [`eden_container::ingest`]; what
//! this adds is reach — `eden-client` and `eden-cli` depend on `eden-store`
//! and must not name `eden-container`, so provisioning policy is
//! surfaced here or it is not surfaced at all.
//!
//! [`port_legacy_archive`] is the launcher's Port step: the
//! ingest, then the **provisioning record** the container arm of
//! [`crate::bootstrap_container_then_legacy`] reads its dependency table from.
//! Without it a ported container is skipped for the archive (`EDEN-5105`), or,
//! with no archive named, refused. The record's write is the backfill's own
//! (`bootstrap::record_checked_table`); the ids come from the archive.
//!
//! # The table rule: the client's group walk
//!
//! Several directory records may name one MFT entry (hard links). The client recognises
//! its executable with a group walk:
//! it looks a kind id up, follows its MFT index
//! to the group, and takes the group's **minimum and maximum file id** as
//! `(baseId, fileId)`. So the current asset of kind `0x1006` (the executable)
//! is the largest file id hard-linked with `0x1006`, and of kind `0x1001`
//! (the dependency table) the largest hard-linked
//! with `0x1001`.
//!
//! **No compressed blob here.** `eden-store` never holds a compressed blob:
//! this function passes a path in and a count out, and every compressed byte
//! stays inside `eden-container`, which already carries the `eden-compress`
//! edge. No new crate edge exists for this.
//!
//! # This is a local file read
//!
//! Nothing on this path opens a socket: it is a read of a file the user already
//! has and a write to a directory Eden already owns.
//!
//! ```no_run
//! # use std::path::Path;
//! # use std::sync::Arc;
//! # fn demo() -> Result<(), Box<dyn std::error::Error>> {
//! let root = eden_container::resolve_container_path(None)?;
//! let container = eden_container::Container::open(&root)?;
//! let report = eden_store::ingest_legacy_archive(
//!     &container,
//!     Path::new(r"<path to archive>"),
//!     eden_store::IngestOptions::default(),
//! )?;
//! println!("{} ingested, {} already held", report.ingested, report.already_held);
//! # Ok(())
//! # }
//! ```

use eden_container::ingest::{IngestError, IngestOptions, IngestReport, IngestWatch, NoWatch};

/// The records a stopped run handled (the cancel message's count).
fn records_done(report: &IngestReport) -> u64 {
    report
        .ingested
        .saturating_add(report.already_held)
        .saturating_add(report.failed)
        .saturating_add(report.left_alone)
}
use eden_container::legacy::LegacyArchive;
use eden_container::{Container, ContainerOptions};
use std::path::Path;
use std::sync::Arc;

use crate::error::StoreError;
use crate::provisioning_record::ProvisioningRecord;

/// The kind id the dependency table is hard-linked with in the archive.
const DEPEND_TABLE_KIND: u32 = 0x1001;

/// The kind id the executable is hard-linked with in the archive.
const EXECUTABLE_KIND: u32 = 0x1006;

/// The file an archive hard-links with the kind id `id`: the announced dependency table or
/// executable. A ported container holds the same bytes under both ids.
#[must_use]
pub const fn kind_file(id: u32, announced: crate::ServerIds) -> Option<u32> {
    match id {
        DEPEND_TABLE_KIND => Some(announced.depend_table_id),
        EXECUTABLE_KIND if announced.latest_exe_id != 0 => Some(announced.latest_exe_id),
        _ => None,
    }
}

/// Why [`port_legacy_archive`] stopped.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PortError {
    /// The archive names no dependency table: no other file id shares
    /// `0x1001`'s MFT entry. Raised **before anything is written**, because
    /// the container it would make has no record to read.
    #[error("the archive names no dependency table (no file id is hard-linked with 0x1001)")]
    NoDependTable,
    /// The ingest stopped: the archive would not open or parse, or the
    /// container refused a write.
    #[error("porting the archive")]
    Ingest(#[from] IngestError),
    /// The archive would not open for the group walk, or the record could not
    /// be written: the table is not in the container or does not parse
    /// ([`StoreError::DependTable`]), or the writer is held
    /// ([`StoreError::Container`]).
    #[error("recording the provisioning record")]
    Store(#[from] StoreError),
    /// The watch asked the run to stop (the launcher's Cancel).
    /// What was ingested is committed and the container is valid; **no
    /// provisioning record was written**, so the container is not yet the
    /// ported archive's. A re-run resumes.
    #[error("the port was cancelled after {done} of {total} records", done = records_done(report), total = report.directory_records)]
    Cancelled {
        /// What the stopped run did.
        report: Box<IngestReport>,
    },
}

/// What kind of fault stopped a port, for a caller that may
/// not name `eden-container`'s errors (the launcher's coded line).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortFailure {
    /// The archive is held open by another program (Windows sharing
    /// violation): `EDEN-4501`.
    SourceLocked,
    /// No file at the archive path: `EDEN-5102`.
    SourceMissing,
    /// Not a readable game archive, or it names no dependency table:
    /// `EDEN-2501`.
    NotAnArchive,
    /// The container's writer is already taken: `EDEN-4502`.
    WriterTaken,
    /// The watch stopped it.
    Cancelled,
    /// Anything else: a container write or the record (`EDEN-5109`).
    Other,
}

impl PortError {
    /// The kind of fault ([`PortFailure`]).
    #[must_use]
    pub fn failure(&self) -> PortFailure {
        const ERROR_SHARING_VIOLATION: i32 = 32;
        let writer = |e: &eden_container::ContainerError| {
            matches!(e, eden_container::ContainerError::WriterLocked { .. })
        };
        // The archive's open: before anything is written, a missing or
        // locked file comes back as the reader's I/O error.
        let opened = |source: &std::io::Error| {
            if source.raw_os_error() == Some(ERROR_SHARING_VIOLATION) {
                PortFailure::SourceLocked
            } else if source.kind() == std::io::ErrorKind::NotFound {
                PortFailure::SourceMissing
            } else {
                PortFailure::Other
            }
        };
        match self {
            Self::Cancelled { .. } => PortFailure::Cancelled,
            Self::Ingest(IngestError::OpenFile { source, .. })
            | Self::Store(StoreError::Legacy {
                error: eden_container::legacy::LegacyError::Io { source, .. },
                ..
            }) => opened(source),
            Self::NoDependTable | Self::Ingest(IngestError::ParseArchive { .. }) => {
                PortFailure::NotAnArchive
            }
            Self::Ingest(IngestError::Container(e)) if writer(e) => PortFailure::WriterTaken,
            Self::Store(StoreError::Container { error, .. }) if writer(error) => {
                PortFailure::WriterTaken
            }
            Self::Store(StoreError::Legacy { .. }) => PortFailure::NotAnArchive,
            _ => PortFailure::Other,
        }
    }
}

/// The launcher's Port step: [`ingest_legacy_archive`],
/// then the provisioning record naming the archive's dependency table and
/// executable, by the table rule (the module docs).
///
/// The ids are read from the archive's directory **first**, so an archive
/// that names no table is refused before the container is touched. The record
/// is written after the ingest, through the same checked write the
/// `record_depend_table` backfill makes: the table must be in the container
/// and parse as a dependency table, and the writer is closed cleanly.
/// It supersedes any earlier record, as each `-image` survey does. The
/// executable id is `0` (not known) when nothing is hard-linked with
/// `0x1006`; it is informational.
///
/// Blocking, minutes long, and it takes the container's writer twice (the
/// ingest's, then the record's), as [`ingest_legacy_archive`] says.
///
/// # Errors
///
/// [`PortError`].
pub fn port_legacy_archive(
    container: &Arc<Container>,
    dat_path: &Path,
    options: IngestOptions,
) -> Result<(IngestReport, ProvisioningRecord), PortError> {
    port_legacy_archive_watched(container, dat_path, options, &mut NoWatch)
}

/// [`port_legacy_archive`] under `watch` (its progress, and a
/// stop between records). A stopped run writes no provisioning record.
///
/// # Errors
///
/// [`PortError`]; [`PortError::Cancelled`] when `watch` stopped it.
pub fn port_legacy_archive_watched(
    container: &Arc<Container>,
    dat_path: &Path,
    options: IngestOptions,
    watch: &mut dyn IngestWatch,
) -> Result<(IngestReport, ProvisioningRecord), PortError> {
    let archive = LegacyArchive::open_path(dat_path).map_err(|error| StoreError::Legacy {
        origin: "port",
        error,
    })?;
    let depend_table =
        largest_hard_link(&archive, DEPEND_TABLE_KIND).ok_or(PortError::NoDependTable)?;
    let latest_exe = largest_hard_link(&archive, EXECUTABLE_KIND).unwrap_or(0);
    drop(archive);

    let report =
        eden_container::ingest::ingest_legacy_archive_watched(container, dat_path, options, watch)?;
    if report.cancelled {
        return Err(PortError::Cancelled {
            report: Box::new(report),
        });
    }
    crate::bootstrap::record_checked_table(
        container,
        depend_table,
        latest_exe,
        "port",
        Some(crate::DataOrigin::IngestHead),
    )?;
    Ok((
        report,
        ProvisioningRecord {
            depend_table,
            latest_exe,
        },
    ))
}

/// The launcher's Port into the container at
/// `root`, created there first when the folder holds none (its
/// `SUPERBLOCK`), then [`port_legacy_archive_watched`] with the default
/// options. What `eden-cli` calls: it may not name `eden-container`,
/// so the open is here.
///
/// # Errors
///
/// [`PortError::Store`] when the container will not be created or opened;
/// otherwise as [`port_legacy_archive_watched`].
pub fn port_game_dat_into(
    root: &Path,
    dat_path: &Path,
    watch: &mut dyn IngestWatch,
) -> Result<(IngestReport, ProvisioningRecord), PortError> {
    let store = |error| StoreError::Container {
        origin: "port",
        error,
    };
    if !root.join("SUPERBLOCK").is_file() {
        Container::create(root, ContainerOptions::default()).map_err(store)?;
    }
    let container = Container::open(root).map_err(store)?;
    port_legacy_archive_watched(&container, dat_path, IngestOptions::default(), watch)
}

/// The largest file id hard-linked with `kind`: the maximum of the group the
/// client's walk returns. `None` if `kind` is not in the directory or no
/// larger file id shares its MFT entry.
/// The client executable stored inside a retail archive (the largest file id
/// hard-linked with kind `0x1006`, as the client finds it) and its bytes.
/// `Ok(None)` when the archive names none.
///
/// # Errors
///
/// [`StoreError::Legacy`] when the archive does not open or the file does
/// not read.
pub fn legacy_executable(dat_path: &Path) -> Result<Option<(u32, Vec<u8>)>, StoreError> {
    let legacy = |error| StoreError::Legacy {
        origin: "executable",
        error,
    };
    let mut archive = LegacyArchive::open_path(dat_path).map_err(legacy)?;
    let Some(id) = largest_hard_link(&archive, EXECUTABLE_KIND) else {
        return Ok(None);
    };
    Ok(Some((id, archive.read_plain(id).map_err(legacy)?)))
}

fn largest_hard_link<R: std::io::Read + std::io::Seek>(
    archive: &LegacyArchive<R>,
    kind: u32,
) -> Option<u32> {
    let slot = archive.find_mft_index(kind)?;
    archive
        .directory_records()
        .filter(|record| record.mft_index == slot)
        .map(|record| record.file_id)
        .max()
        .filter(|&largest| largest > kind)
}

/// Ingests every file a retail archive lists into Eden's container, so the
/// bytes the shipping client renders from are what [`crate::AssetSource`]
/// serves.
///
/// Idempotent: a payload the container already holds byte-for-byte is skipped,
/// so re-running after an interruption resumes rather than restarting. See
/// [`eden_container::ingest`] for the collision policy and what superseding
/// gives up.
///
/// Blocking, and deliberately not on [`crate::IoPool`]: this is a
/// minutes-long bulk operation that takes the container's single writer, not
/// a read to be interleaved with frame work. A caller that must stay
/// responsive runs it on a thread of its own.
///
/// # Errors
///
/// [`IngestError`] if the archive will not open or parse, or if the container
/// refuses a write — including [`eden_container::ContainerError::WriterLocked`]
/// when another writer is outstanding. A record that will not read or decode
/// is counted in the report, not returned as an error.
pub fn ingest_legacy_archive(
    container: &Arc<Container>,
    dat_path: &Path,
    options: IngestOptions,
) -> Result<IngestReport, IngestError> {
    eden_container::ingest::ingest_legacy_archive(container, dat_path, options)
}
