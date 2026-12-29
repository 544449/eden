//! Ingesting a retail archive into Eden's own container.
//!
//! One direction only: retail bytes in, Eden container out. Nothing here
//! writes to the `.dat`, and nothing here touches the network.
//!
//! ```text
//! legacy::LegacyArchive::directory_records()
//!     -> read_raw(head stream)                              one thread
//!     -> eden_compress::decompress_into -> PackedRecord     every core
//!     -> ContainerWriter::append, in the order read         one thread
//! ```
//!
//! Packing is about nine tenths of the work ([`crate::format::codec::encode`]),
//! and a file's bytes do not depend on another's: the container is the same,
//! byte for byte, as one thread would write it.
//!
//! The two halves it joins carry their own notes — [`crate::legacy`] for the
//! archive layout, `eden-compress` for the codec.
//!
//! # Why this exists
//!
//! The file service's model assets are a **different variant** from the ones
//! the retail client caches: they can carry geometry chunk `0x0BB8` where the
//! cached ones carry `0x0FA0`, and may not parse. `AssetId::raw()` is the
//! game's file id, so **there is no mapping to build** — only content to
//! replace.
//!
//! # Collision policy
//!
//! [`CollisionPolicy::Supersede`] is the default, and it is a deliberate
//! choice against the assets already in the container:
//!
//! - The retail archive is the shipping client's **own** cache. It is by
//!   construction the variant the real client renders from, and it is the
//!   variant `eden-assets` parses. The service's answer to a bare
//!   file id request is not.
//! - A binding whose stored record reads back as the candidate's bytes is
//!   **skipped, not rewritten** ([`IngestReport::already_held`]), so ids that
//!   already agree cost no writes and no heap.
//! - An id the container holds and the `.dat` directory does **not** name is
//!   never touched. Ingest only ever visits ids the archive lists.
//!
//! **What becomes unrecoverable:** nothing that was not already re-obtainable.
//! A superseded record's bytes stay in the heap — [`crate::writer`] appends
//! and rebinds, and compaction is not built — but they are unreachable through
//! the index, so the *service* variant of every colliding id is effectively
//! lost to this container and must be re-provisioned from the file service to
//! come back. That variant is the one that does not parse, which is the trade
//! being made on purpose. Use [`CollisionPolicy::OnlyAbsent`] to fill gaps
//! without giving anything up.
//!
//! **Disk cost:** superseding does not reclaim. Expect the heap to grow by
//! roughly the ingested plaintext volume (LZ4-compressed per record) on top of
//! what is already there.
//!
//! # The three parser questions
//!
//! **What is the minimum valid input?** Whatever [`LegacyArchive::open`]
//! accepts — a 32-byte header naming an MFT that contains system slots 1, 2
//! and 3 — plus a directory. An archive whose directory has **zero** live
//! records is valid input and produces a report of all zeros; it is not an
//! error.
//!
//! **What is the maximum allocation it can be induced to make?** Per record,
//! two live buffers, and both are **decoded-side** bounds rather than on-disk
//! ones:
//!
//! | Buffer | Bound |
//! |---|---|
//! | the raw stream, allocated by [`LegacyArchive::read_raw`] | refused before the read unless `entry.size < `[`MAX_STORED_BYTES`], so **at most 66,060,287 B** |
//! | the decoded payload | sized from the extent's trailing `u32`, refused unless it is `< `[`MAX_STORED_BYTES`], so **at most 66,060,287 B** |
//!
//! A batch holds its raw streams until each is packed, then its packed
//! records, and neither is longer than the payload: at most
//! [`IngestOptions::batch_bytes`] and one record's overshoot (64 MiB and
//! 63 MiB by default). Beside it each core holds one decoded payload and its
//! packed form, all of them out of that same batch. Then there are the walk
//! plan, 16 bytes per live directory record (≈2.7 MiB for retail's 171,257),
//! and the failure sample, [`IngestOptions::max_failure_samples`] short
//! strings.
//!
//! Two allocations here are **not** tightened by this module and are stated
//! rather than glossed: [`LegacyArchive::open`] sizes the MFT buffer and the
//! directory buffer from header fields bounded only against the **real file
//! length**, so opening an `N`-byte archive can allocate `O(N)` before ingest
//! sees a record. That is [`crate::legacy`]'s documented bound and this module
//! inherits it unchanged. For retail's 4.2 GB archive those two buffers are
//! ~4.1 MiB and ~1.4 MiB in practice.
//!
//! **What happens on truncation, unknown version, invalid offset?** Structural
//! faults in the header, MFT or directory abort the run as
//! [`IngestError::ParseArchive`] — there is nothing to ingest from an archive
//! that will not open. Faults in a **single record** — a truncated payload, an
//! offset outside the file, a CRC mismatch, an unknown compression selector, a
//! declared length that overflows the ceiling, a stream that will not
//! decompress — are **counted and named, and the walk continues**
//! ([`IngestReport::failed`] and the per-kind counters). The legacy format has
//! no version field at all, so there is no unknown-version branch to take.
//!
//! Container-side failures are the exception and **do** abort: a failed append
//! or commit means the disk or the container is wrong. Everything committed
//! before the failure stays committed and is skipped by the next run.
//!
//! # Idempotent and resumable
//!
//! Every batch commits ([`ContainerWriter::commit`]), so an interrupted run
//! keeps everything up to its last commit; the partial tail is truncated at the
//! next open. A re-run re-reads and re-decodes the archive — that part is not
//! skippable, since byte-identity is the skip test — but writes nothing it
//! already holds intact; a damaged record is written again. Running it twice
//! over an unchanged archive therefore reports `ingested: 0` the second time.

use crate::container::{CommitOp, Container};
use crate::error::ContainerError;
use crate::format::record::MAX_STORED_BYTES;
use crate::legacy::{Compression, LegacyArchive, LegacyError, RawStream, split_plain_size_trailer};
use crate::writer::{ContainerWriter, PackedRecord};
use eden_core::{AssetId, SourceKey};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

/// What to do about a file id the container already binds.
///
/// See the module docs for why [`Self::Supersede`] is the default and what it
/// gives up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CollisionPolicy {
    /// Write the retail bytes, superseding any existing binding whose content
    /// differs. A byte-identical binding is skipped rather than rewritten.
    #[default]
    Supersede,
    /// Write only file ids the container does not already bind. Existing
    /// bindings are left exactly as they are.
    OnlyAbsent,
}

/// How an ingest run is tuned.
#[derive(Debug, Clone, Copy)]
pub struct IngestOptions {
    /// What to do about an id the container already binds.
    pub collision: CollisionPolicy,
    /// How much decoded payload to accumulate before committing a batch.
    ///
    /// This is the **durability boundary**: a crash loses at most this much
    /// work. It is also the dominant term in the resident set.
    pub batch_bytes: u64,
    /// Emit a `tracing` progress line every this many records. `0` disables
    /// per-record progress; the final summary is always emitted.
    pub progress_every: u64,
    /// How many failing file ids to name in [`IngestReport::failure_samples`].
    /// All failures are counted regardless.
    pub max_failure_samples: usize,
}

impl Default for IngestOptions {
    fn default() -> Self {
        Self {
            collision: CollisionPolicy::Supersede,
            batch_bytes: 64 * 1024 * 1024,
            progress_every: 10_000,
            max_failure_samples: 32,
        }
    }
}

/// What one ingest run did.
///
/// `directory_records == ingested + already_held + left_alone + failed`, and
/// `failed` is the sum of the four per-kind counters.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct IngestReport {
    /// Live `{fileId, mftIndex}` records the archive's directory listed.
    pub directory_records: u64,
    /// Assets written into the container by this run.
    pub ingested: u64,
    /// Assets the container already held with a byte-identical payload.
    pub already_held: u64,
    /// Assets skipped by [`CollisionPolicy::OnlyAbsent`].
    pub left_alone: u64,
    /// Records that could not be turned into a payload. The sum of the four
    /// counters below.
    pub failed: u64,
    /// The directory named an MFT slot that holds no entry.
    pub failed_head_entry: u64,
    /// The head stream could not be read — truncation, a bad offset, a CRC
    /// mismatch, an unknown compression selector, a broken chain.
    pub failed_read: u64,
    /// The on-disk or decoded length is at or above [`MAX_STORED_BYTES`], so
    /// the container could not hold it anyway.
    pub failed_oversize: u64,
    /// The payload would not decompress.
    pub failed_decompress: u64,
    /// Total decoded bytes actually written.
    pub plain_bytes: u64,
    /// Up to [`IngestOptions::max_failure_samples`] `(fileId, reason)` pairs,
    /// so a failure count is diagnosable without a re-run.
    pub failure_samples: Vec<(u32, String)>,
    /// The run stopped early because its [`IngestWatch`] asked
    /// (the launcher's Cancel). Everything counted was committed; the rest
    /// of the directory was not visited, and a re-run resumes.
    pub cancelled: bool,
}

/// What watches an ingest run — its progress, and whether to
/// stop. The launcher's Port runs one on a worker thread and passes the
/// counts to its window; [`NoWatch`] is the plain run.
pub trait IngestWatch {
    /// Record `done` of `total` (directory records, in walk order) has been
    /// reached. Called once per record, then once with `done == total` when
    /// the walk completes; it must be cheap.
    fn progress(&mut self, done: u64, total: u64) {
        let _ = (done, total);
    }

    /// Whether to stop before the next record. A stop commits what is
    /// batched and closes the writer cleanly, so the container stays valid
    /// and a re-run skips everything already written.
    fn cancelled(&mut self) -> bool {
        false
    }
}

/// An [`IngestWatch`] that watches nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoWatch;

impl IngestWatch for NoWatch {}

/// A fault that stops the whole run.
///
/// Per-record faults are *not* here: they are counted in [`IngestReport`].
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum IngestError {
    /// The `.dat` could not be opened.
    #[error("opening the legacy archive `{path}`")]
    OpenFile {
        /// The path that was tried.
        path: PathBuf,
        /// The underlying IO failure.
        #[source]
        source: std::io::Error,
    },
    /// The `.dat`'s header, MFT or directory would not parse.
    #[error("parsing the legacy archive `{path}`")]
    ParseArchive {
        /// The path that was tried.
        path: PathBuf,
        /// The structural fault.
        #[source]
        source: LegacyError,
    },
    /// The container refused a write: the whole ingest fails.
    #[error("writing to the container")]
    Container(#[from] ContainerError),
}

/// Ingests every file the archive's directory lists into `container`.
///
/// The container is written through its one [`ContainerWriter`], so this fails
/// with [`ContainerError::WriterLocked`] if another writer is outstanding.
///
/// # Errors
///
/// [`IngestError`] — the archive would not open or parse, or the container
/// refused a write. A record that will not read or decode is **not** an error;
/// see [`IngestReport::failed`].
pub fn ingest_legacy_archive(
    container: &Arc<Container>,
    dat_path: &Path,
    options: IngestOptions,
) -> Result<IngestReport, IngestError> {
    ingest_legacy_archive_watched(container, dat_path, options, &mut NoWatch)
}

/// [`ingest_legacy_archive`] under `watch`: its progress per record, and a
/// stop between records when it asks ([`IngestReport::cancelled`]).
///
/// # Errors
///
/// As [`ingest_legacy_archive`]. A cancelled run is `Ok`.
pub fn ingest_legacy_archive_watched(
    container: &Arc<Container>,
    dat_path: &Path,
    options: IngestOptions,
    watch: &mut dyn IngestWatch,
) -> Result<IngestReport, IngestError> {
    let file = File::open(dat_path).map_err(|source| IngestError::OpenFile {
        path: dat_path.to_path_buf(),
        source,
    })?;
    let mut archive = LegacyArchive::open(file).map_err(|source| IngestError::ParseArchive {
        path: dat_path.to_path_buf(),
        source,
    })?;

    let steps = walk_plan(&archive);
    let mut report = IngestReport {
        directory_records: u64::try_from(steps.len()).unwrap_or(u64::MAX),
        ..IngestReport::default()
    };
    // An archive path is a user-profile path and does not survive
    // above DEBUG. `records` is the discriminator that remains -- an ingest run
    // has exactly one archive, and the directory-record count identifies which
    // one far more usefully than the install directory does.
    tracing::debug!(
        path = %dat_path.display(),
        "legacy ingest: the archive being read"
    );
    tracing::info!(
        records = report.directory_records,
        policy = ?options.collision,
        "legacy ingest starting"
    );

    let mut writer = container.open_writer()?;
    let mut batch: Vec<Read> = Vec::new();
    let mut batch_bytes: u64 = 0;
    let mut seen: u64 = 0;

    for step in steps {
        if watch.cancelled() {
            report.cancelled = true;
            break;
        }
        watch.progress(seen, report.directory_records);
        seen = seen.saturating_add(1);
        if options.progress_every != 0 && seen.checked_rem(options.progress_every) == Some(0) {
            tracing::info!(
                seen,
                of = report.directory_records,
                ingested = report.ingested,
                already_held = report.already_held,
                failed = report.failed,
                "legacy ingest progress"
            );
        }

        let id = AssetId::from_raw(u64::from(step.file_id));
        if options.collision == CollisionPolicy::OnlyAbsent && container.contains(id) {
            report.left_alone = report.left_alone.saturating_add(1);
            continue;
        }

        let raw = read_record(&mut archive, &step);
        batch_bytes = batch_bytes.saturating_add(raw.as_ref().map_or(0, plain_len));
        batch.push((step.file_id, raw));

        if batch_bytes >= options.batch_bytes {
            flush(&mut writer, container, &mut batch, &mut report, &options)?;
            batch_bytes = 0;
        }
    }

    flush(&mut writer, container, &mut batch, &mut report, &options)?;
    writer.close()?;
    if !report.cancelled {
        watch.progress(report.directory_records, report.directory_records);
    }

    tracing::info!(
        records = report.directory_records,
        ingested = report.ingested,
        already_held = report.already_held,
        left_alone = report.left_alone,
        failed = report.failed,
        plain_bytes = report.plain_bytes,
        cancelled = report.cancelled,
        "legacy ingest finished"
    );
    Ok(report)
}

/// One directory record: the stream that will be read, and `size`, the size
/// of that stream's entry. `offset` is the head entry's and exists only to
/// order the walk.
#[derive(Debug, Clone, Copy)]
struct Step {
    offset: u64,
    file_id: u32,
    mft_index: u32,
    stream: u16,
    size: u32,
}

/// Resolves every live directory record to its head entry and orders the walk
/// by on-disk offset.
///
/// Ordering is a read-throughput decision and nothing else: the directory is
/// in hash-bucket order, so walking it as listed turns a 4.2 GB sequential
/// scan into ~171k random seeks. It changes the order ids are written in and
/// nothing about which bytes land under which id.
///
/// A record naming an empty MFT slot is kept, with `size == 0`, so the walk
/// counts it as a failure rather than silently shrinking the total.
fn walk_plan<R: std::io::Read + std::io::Seek>(archive: &LegacyArchive<R>) -> Vec<Step> {
    let mut plan: Vec<Step> = archive
        .directory_records()
        .map(|record| {
            let entry = archive.entry(record.mft_index);
            let head = entry.map_or(0, |e| e.stream_index);
            let find = |stream| {
                archive
                    .walk_chain(record.mft_index, stream, record.file_id)
                    .ok()
                    .and_then(|at| archive.entry(at))
                    .map(|e| (stream, e.size))
            };
            // The size of the entry `read_raw` reads: a model's head is its
            // stream 2, but stream 0 is the one read. The client's own file 2
            // has a stream 2 and no stream 0: its head.
            let stored = stored_stream(head);
            let (stream, size) = find(stored)
                .or_else(|| find(u16::from(head)))
                .unwrap_or((stored, 0));
            Step {
                offset: entry.map_or(u64::MAX, |e| e.offset),
                file_id: record.file_id,
                mft_index: record.mft_index,
                stream,
                size,
            }
        })
        .collect();
    plan.sort_unstable_by_key(|s| s.offset);
    plan
}

/// The stream a model's bloat is written to beside its served stream 0
/// (derived from the model file).
const MODEL_BLOAT_STREAM: u8 = 2;

/// The stream ported for a record whose head is
/// `head`. A retail archive holds a model's served stream 0 **and** its bloat
/// as stream 2; Eden's container keeps one payload per id, so it keeps stream 0,
/// as a download stores a model (`eden_client::setup::download::ServiceForm`):
/// a model's UI impostor chunks (`0x0FA3` / `0x0FAA`) live only there, and
/// the model readers expand it. Every other head is kept (a map's stream 1, a
/// texture's replaced stream 0). Assumed: a stream-2 head with a stream 0
/// behind it is always a model's (or a skeleton's) bloat.
fn stored_stream(head: u8) -> u16 {
    if head == MODEL_BLOAT_STREAM {
        0
    } else {
        u16::from(head)
    }
}

/// Reads one record's head stream.
///
/// The `Err` is a human-readable reason, not a domain error: every one of them
/// is counted rather than propagated, and the report keeps a bounded sample of
/// the strings for diagnosis.
fn read_record<R: std::io::Read + std::io::Seek>(
    archive: &mut LegacyArchive<R>,
    step: &Step,
) -> Result<RawStream, Failure> {
    if archive.entry(step.mft_index).is_none() {
        return Err(Failure::head_entry(format!(
            "directory names MFT slot {} which holds no entry",
            step.mft_index
        )));
    }
    // Refused *before* the read and counted as oversize. `step.size` is the
    // entry `read_raw` reads, which also refuses an extent at or above
    // `MAX_EXTENT_BYTES` before allocating. Nothing is lost: `put` refuses a
    // payload at or above this ceiling too.
    if u64::from(step.size) >= MAX_STORED_BYTES {
        return Err(Failure::oversize(format!(
            "on-disk size {} is at or above the {MAX_STORED_BYTES} ceiling",
            step.size
        )));
    }

    archive
        .read_raw(SourceKey::Archive {
            file_id: step.file_id,
            stream: step.stream,
        })
        .map_err(|e| Failure::read(e.to_string()))
}

/// The length `raw` says it decodes to; [`plaintext`] refuses one at or above
/// [`MAX_STORED_BYTES`].
fn plain_len(raw: &RawStream) -> u64 {
    match raw.compression {
        Compression::Stored => u64::try_from(raw.bytes.len()).unwrap_or(u64::MAX),
        Compression::Compressed => split_plain_size_trailer(&raw.bytes)
            .map_or(0, |(_, declared)| u64::from(declared))
            .min(MAX_STORED_BYTES),
    }
}

/// Turns a raw stream into its decoded payload.
///
/// `Stored` is verbatim. For `Compressed`, the extent ends with the
/// `{u16 8, i16 0x8001, u32 plain}` trailer record, which carries the decoded
/// length and is **not** part of the compressed stream: the legacy reader's
/// own `split_plain_size_trailer`, shared so the two cannot drift (neither
/// passes the trailer to the decoder). The length is bounded
/// against [`MAX_STORED_BYTES`] before it sizes anything, because it is a
/// length field read out of the file being parsed.
fn plaintext(raw: RawStream) -> Result<Vec<u8>, Failure> {
    match raw.compression {
        Compression::Stored => Ok(raw.bytes),
        Compression::Compressed => {
            let (body, declared) = split_plain_size_trailer(&raw.bytes).ok_or_else(|| {
                Failure::decompress(format!(
                    "compressed extent of {} B does not end with a plaintext-size trailer record",
                    raw.bytes.len()
                ))
            })?;
            if u64::from(declared) >= MAX_STORED_BYTES {
                return Err(Failure::oversize(format!(
                    "declared decoded length {declared} is at or above the {MAX_STORED_BYTES} ceiling"
                )));
            }
            let mut out = vec![0u8; usize::try_from(declared).unwrap_or(0)];
            eden_compress::decompress_into(body, &mut out, None)
                .map_err(|e| Failure::decompress(e.to_string()))?;
            Ok(out)
        }
    }
}

/// Whether the container already holds exactly `plain` under `id`.
///
/// The index's `plain_len` is in memory and rules out most collisions with no
/// IO. A length match pays for the whole record: its header alone would call a
/// record whose stored bytes are damaged held, and no later import would
/// repair it.
fn already_identical(container: &Container, id: AssetId, plain: &[u8]) -> bool {
    let Some(entry) = container.index_entry(id) else {
        return false;
    };
    if u64::from(entry.plain_len) != u64::try_from(plain.len()).unwrap_or(u64::MAX) {
        return false;
    }
    container.read(id).is_ok_and(|stored| stored == plain)
}

/// A record as read: its file id and raw stream.
type Read = (u32, Result<RawStream, Failure>);

/// What a record turned into.
enum Packed {
    /// The container holds it already.
    Held,
    New {
        plain_len: u64,
        record: PackedRecord,
    },
    Failed(Failure),
}

/// Decodes and packs one record.
fn pack(container: &Container, (file_id, raw): Read) -> Result<Packed, ContainerError> {
    let plain = match raw.and_then(plaintext) {
        Ok(plain) => plain,
        Err(failure) => return Ok(Packed::Failed(failure)),
    };
    let id = AssetId::from_raw(u64::from(file_id));
    if already_identical(container, id, &plain) {
        return Ok(Packed::Held);
    }
    Ok(Packed::New {
        plain_len: u64::try_from(plain.len()).unwrap_or(u64::MAX),
        record: PackedRecord::new(id, &plain)?,
    })
}

/// [`pack`] on every core; the results in the batch's order.
fn pack_all(container: &Container, batch: Vec<Read>) -> Result<Vec<(u32, Packed)>, ContainerError> {
    let threads = std::thread::available_parallelism()
        .map_or(1, std::num::NonZero::get)
        .min(batch.len());
    let queue = Mutex::new(batch.into_iter().enumerate());
    let take = || queue.lock().unwrap_or_else(PoisonError::into_inner).next();
    let work = || {
        std::iter::from_fn(take)
            .map(|(at, read)| (at, read.0, pack(container, read)))
            .collect::<Vec<_>>()
    };
    let mut done = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        workers
            .into_iter()
            .flat_map(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect::<Vec<_>>()
    });
    done.sort_unstable_by_key(|&(at, ..)| at);
    done.into_iter()
        .map(|(_, file_id, packed)| Ok((file_id, packed?)))
        .collect()
}

/// Packs, writes and commits one batch, and checkpoints the index log if it
/// has grown past the threshold. Without the checkpoint a 171k-asset run
/// leaves a delta log longer than the index.
fn flush(
    writer: &mut ContainerWriter,
    container: &Container,
    batch: &mut Vec<Read>,
    report: &mut IngestReport,
    options: &IngestOptions,
) -> Result<(), ContainerError> {
    for (file_id, packed) in pack_all(container, std::mem::take(batch))? {
        match packed {
            Packed::Held => report.already_held = report.already_held.saturating_add(1),
            Packed::New { plain_len, record } => {
                writer.append(&record)?;
                report.ingested = report.ingested.saturating_add(1);
                report.plain_bytes = report.plain_bytes.saturating_add(plain_len);
            }
            Packed::Failed(failure) => {
                record_failure(report, options.max_failure_samples, file_id, &failure);
            }
        }
    }
    writer.commit(CommitOp::Ingest)?;
    if writer.should_checkpoint() {
        writer.checkpoint()?;
    }
    Ok(())
}

/// A per-record fault: which counter it belongs to, and what to say about it.
struct Failure {
    kind: FailureKind,
    reason: String,
}

#[derive(Clone, Copy)]
enum FailureKind {
    HeadEntry,
    Read,
    Oversize,
    Decompress,
}

impl Failure {
    fn head_entry(reason: String) -> Self {
        Self {
            kind: FailureKind::HeadEntry,
            reason,
        }
    }
    fn read(reason: String) -> Self {
        Self {
            kind: FailureKind::Read,
            reason,
        }
    }
    fn oversize(reason: String) -> Self {
        Self {
            kind: FailureKind::Oversize,
            reason,
        }
    }
    fn decompress(reason: String) -> Self {
        Self {
            kind: FailureKind::Decompress,
            reason,
        }
    }
}

/// Counts one failure and keeps its text if the sample is not yet full.
fn record_failure(report: &mut IngestReport, max_samples: usize, file_id: u32, failure: &Failure) {
    report.failed = report.failed.saturating_add(1);
    let counter = match failure.kind {
        FailureKind::HeadEntry => &mut report.failed_head_entry,
        FailureKind::Read => &mut report.failed_read,
        FailureKind::Oversize => &mut report.failed_oversize,
        FailureKind::Decompress => &mut report.failed_decompress,
    };
    *counter = counter.saturating_add(1);
    if report.failure_samples.len() < max_samples {
        report
            .failure_samples
            .push((file_id, failure.reason.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::{split_plain_size_trailer, stored_stream};

    /// A model's record (head stream 2, its bloat)
    /// is ported as its served stream 0, as a download stores it; a map's
    /// stream 1 and a single-stream record as their head.
    /// Fails when the port keeps a model's stream 2 (its UI impostor chunks,
    ///     only in stream 0, are lost).
    #[test]
    fn a_model_is_ported_as_its_served_stream_0() {
        assert_eq!(stored_stream(2), 0, "a model: stream 0");
        assert_eq!(stored_stream(1), 1, "a map: its bloat");
        assert_eq!(stored_stream(0), 0, "one stream");
    }

    #[test]
    fn a_slice_too_short_or_without_the_record_is_refused() {
        // Fails if the length is taken by indexing rather than `checked_sub` +
        //     `split_at`, or if a bare trailing u32 is accepted as a trailer.
        for len in 0..8usize {
            assert_eq!(split_plain_size_trailer(&vec![0u8; len]), None, "len {len}");
        }
        assert_eq!(split_plain_size_trailer(&[0u8; 12]), None);
    }
}
