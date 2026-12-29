//! The single writer, and the commit protocol.
//!
//! Eden-original; no reference-project provenance.
//!
//! **The commit ordering is frozen, and reordering it is a durability change,
//! not a refactor:**
//!
//! 1. Append records to the open segment. No durability requirement yet.
//! 2. `fsync` the segment.
//! 3. Append to the delta log, in this order: a `CommitIntent`, the index
//!    records, then a `CommitDone`. `fsync` the log **once**.
//! 4. Write the **non-authoritative** superblock slot with the bumped
//!    generation and the new high-water mark. `fsync` `SUPERBLOCK`.
//!
//! **Step 4 is the commit point.** Everything before it is invisible;
//! everything after is durable. Three `fsync`s — the journal records in step 3
//! ride the `fsync` the index log already needed, so post-mortem durability is
//! free rather than a fourth sync.
//!
//! # Exactly one writer, enforced twice
//!
//! - **By type.** [`ContainerWriter`] is neither `Clone` nor constructible
//!   except via [`Container::open_writer`], which fails if one is outstanding.
//! - **By file.** `LOCK` is opened without sharing and holds the writer's pid
//!   so a stale lock can be *diagnosed*. It is **never broken automatically**;
//!   `eden-cli container unlock --force` exists and requires a human.
//!
//! # What a dropped writer leaves behind
//!
//! Nothing that matters. The cancellation contract — *"a
//! half-written container entry after a dropped future is a bug, not a
//! tolerable outcome"* — is satisfied by the commit protocol itself rather
//! than by any unwinding logic here: an abandoned writer leaves at worst
//! unreferenced bytes in the open segment past the committed high-water mark,
//! and the design truncates them at the next open. That is the property that
//! makes *"fail the whole ingest"* a one-line rule instead of an
//! unaffordable one.

use crate::container::{
    CommitOp, Container, LOCK_FILE, SUPERBLOCK_FILE, first_record_offset, unix_nanos,
    write_and_sync,
};
use crate::error::{ContainerError, FormatError};
use crate::format::codec::encode;
use crate::format::index::{IndexEntry, IndexSnapshot};
use crate::format::log::{
    CommitDone, CommitIntent, LogRecord, index_log_name, index_snapshot_name,
};
use crate::format::record::{MAX_STORED_BYTES, RecordHeader, record_span};
use crate::format::segment::{
    SEGMENT_TRAILER_BYTES, SegmentHeader, SegmentTrailer, segment_file_name,
};
use crate::format::superblock::{SUPERBLOCK_BYTES, Superblock};
use crate::format::{digest128, hash64};
use crate::offset::ContainerOffset;
use crate::sweep::{Swept, sweep_index_generations};
use eden_core::AssetId;
use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Guards `Container::open_writer` against a second writer in this process.
///
/// Per container, not global: two containers in one process are legitimate
/// (`eden-cli` copying one to another). The flag lives in the `Container`, and
/// this type is only the RAII half.
#[derive(Debug)]
struct WriterSlot(Arc<AtomicBool>);

impl Drop for WriterSlot {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// The one writer.
///
/// Not `Clone`, and constructible only through [`Container::open_writer`].
#[derive(Debug)]
pub struct ContainerWriter {
    container: Arc<Container>,
    /// Held open for the writer's whole life. Dropping it releases the OS
    /// lock, which is what makes process death release it too.
    _lock: File,
    _slot: WriterSlot,
    segment: File,
    segment_path: PathBuf,
    segment_id: u32,
    segment_records: u64,
    record_count: u64,
    /// Where the next record goes. Advanced by an append, published by a
    /// commit; a crash between the two leaves garbage, not corruption.
    write_pos: ContainerOffset,
    superblock: Superblock,
    index: IndexSnapshot,
    pending: Vec<IndexEntry>,
    pending_bytes: u64,
    log: File,
    log_path: PathBuf,
    log_bytes: u64,
    seq: u64,
    swept: Swept,
    /// A failed log append could not be rolled back, so the log may end in a
    /// torn record; every later commit is refused rather than written behind it.
    failed: bool,
    /// Test seam: the next log append writes only this many bytes, then fails.
    #[cfg(test)]
    torn_log_append: Option<usize>,
}

/// One asset packed for the segment: all of a [`ContainerWriter::put`] that
/// needs no writer. Packing is most of an ingest's time, so an ingest packs on
/// every core and appends in order.
#[derive(Debug)]
pub struct PackedRecord {
    header: RecordHeader,
    stored: Vec<u8>,
}

impl PackedRecord {
    /// Packs `plain` under `id`.
    ///
    /// **Choosing the codec is the container's decision and nobody else's**
    /// — LZ4 is tried and the smaller result kept, so an
    /// incompressible payload lands as `Codec::None`.
    ///
    /// # Errors
    ///
    /// [`FormatError::DeclaredSizeExceedsLimit`] if `plain` is at or above the
    /// container's own ceiling. That ceiling is deliberately a different
    /// constant from the protocol's; see [`MAX_STORED_BYTES`].
    pub fn new(id: AssetId, plain: &[u8]) -> Result<Self, ContainerError> {
        let plain_len = u64::try_from(plain.len()).unwrap_or(u64::MAX);
        if plain_len >= MAX_STORED_BYTES {
            return Err(FormatError::DeclaredSizeExceedsLimit {
                declared: plain_len,
                limit: MAX_STORED_BYTES,
            }
            .into());
        }
        let (codec, stored) = encode(plain);
        let header = RecordHeader {
            id,
            codec,
            flags: 0,
            stored_len: u32::try_from(stored.len()).unwrap_or(u32::MAX),
            plain_len: u32::try_from(plain.len()).unwrap_or(u32::MAX),
            stored_hash: hash64(&stored),
            content_digest: digest128(plain),
        };
        Ok(Self { header, stored })
    }
}

impl Container {
    /// Takes the writer.
    ///
    /// # Errors
    ///
    /// - [`ContainerError::ReadOnly`] if the container is on storage that
    ///   takes no writes ([`Container::is_read_only`]), before `LOCK` is
    ///   touched or the writer flag taken.
    /// - [`ContainerError::WriterLocked`] if a writer is already outstanding
    ///   in this process, or `LOCK` is held by another one.
    /// - [`ContainerError::Io`] for a file that cannot be opened.
    pub fn open_writer(self: &Arc<Self>) -> Result<ContainerWriter, ContainerError> {
        if self.is_read_only() {
            return Err(ContainerError::ReadOnly {
                path: self.root().to_path_buf(),
            });
        }
        ContainerWriter::new(Arc::clone(self))
    }

    /// The per-container writer flag. Lives here so the guard is scoped to the
    /// container rather than to the process.
    pub(crate) fn writer_flag(&self) -> &Arc<AtomicBool> {
        &self.writer_outstanding
    }
}

impl ContainerWriter {
    fn new(container: Arc<Container>) -> Result<Self, ContainerError> {
        let flag = Arc::clone(container.writer_flag());
        if flag
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(ContainerError::WriterLocked {
                path: container.root().to_path_buf(),
                pid: Some(std::process::id()),
            });
        }
        let slot = WriterSlot(flag);

        let lock_path = container.root().join(LOCK_FILE);
        let lock = open_exclusive(&lock_path).map_err(|e| {
            if lock_is_held(&e) {
                ContainerError::WriterLocked {
                    path: container.root().to_path_buf(),
                    pid: None,
                }
            } else {
                ContainerError::io("lock container", &lock_path, e)
            }
        })?;
        write_pid(&lock, &lock_path)?;

        // LOCK is ours: no other writer can move the superblock from here on.
        // The state this `Container` was opened with may predate another
        // handle's commits, and truncating to *its* high-water mark would
        // destroy them.
        container.refresh()?;
        let superblock = container.superblock();
        let index = container.index_clone();

        let segment_id = superblock.open_segment;
        let segment_path = container
            .root()
            .join("heap")
            .join(segment_file_name(segment_id));
        let segment = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&segment_path)
            .map_err(|e| ContainerError::io("open segment for append", &segment_path, e))?;

        // truncate the open segment to the committed high-water
        // mark. Everything past it is a partial record from an interrupted
        // append -- unreferenced, so garbage rather than corruption.
        segment
            .set_len(superblock.high_water.get())
            .map_err(|e| ContainerError::io("truncate segment to high water", &segment_path, e))?;

        let log_path = container
            .root()
            .join("index")
            .join(index_log_name(superblock.index_generation));
        let log_bytes_on_disk = std::fs::metadata(&log_path)
            .map_err(|e| ContainerError::io("stat index log", &log_path, e))?
            .len();
        let replayed =
            crate::format::log::replay(&crate::io::read_whole(&log_path)?, superblock.generation);
        let mut log = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&log_path)
            .map_err(|e| ContainerError::io("open index log for append", &log_path, e))?;
        // Recovery, both cases together: a torn tail and a complete-but-
        // unpublished generation are both truncated back to what the
        // superblock actually named. This is the destructive step recovery
        // reported at open.
        if replayed.committed_bytes != log_bytes_on_disk {
            log.set_len(replayed.committed_bytes)
                .map_err(|e| ContainerError::io("truncate index log", &log_path, e))?;
        }
        log.seek(SeekFrom::Start(replayed.committed_bytes))
            .map_err(|e| ContainerError::io("seek index log", &log_path, e))?;

        // No sweep here. The
        // sweep runs at the END of `checkpoint`, and only there. A
        // checkpoint-only sweep is what bounds `index/` at `named.len() +
        // GENERATIONS_KEPT` generations -- FOUR, since the two superblock slots
        // name two different index generations at the moment a checkpoint
        // sweeps (not `GENERATIONS_KEPT + 1`). Every checkpoint both creates a
        // generation and removes one.
        let write_pos = superblock.high_water;
        Ok(Self {
            container,
            _lock: lock,
            _slot: slot,
            segment,
            segment_path,
            segment_id,
            segment_records: 0,
            record_count: superblock.record_count,
            write_pos,
            seq: superblock.generation,
            superblock,
            index,
            pending: Vec::new(),
            pending_bytes: 0,
            log,
            log_path,
            log_bytes: replayed.committed_bytes,
            swept: Swept::default(),
            failed: false,
            #[cfg(test)]
            torn_log_append: None,
        })
    }

    /// What this writer's sweeps have removed since it was opened.
    ///
    /// Sweeping is the writer's act, so a reader's [`crate::Recovery`] would
    /// carry a permanently-zero copy of it — the trap `format::superblock`'s
    /// module docs name about `writer_start_time`. Cumulative across every
    /// [`Self::checkpoint`], because each field counts a thing that happened.
    ///
    /// This is **not** a durable record and none is needed: a correct sweep's effect is a pure
    /// function of the superblock, so a journal record would only restate it.
    #[must_use]
    pub const fn swept(&self) -> Swept {
        self.swept
    }

    /// Durably records `plain` under `id`, superseding any previous payload.
    ///
    /// Appends and commits in one step. Bulk work should use [`Self::put`]
    /// followed by a single [`Self::commit`]: per-entry committing during a
    /// 150k-asset ingest is commit-bound.
    ///
    /// # Errors
    ///
    /// As [`Self::put`] and [`Self::commit`].
    pub fn put_and_commit(&mut self, id: AssetId, plain: &[u8]) -> Result<(), ContainerError> {
        self.put(id, plain)?;
        self.commit(CommitOp::Stream)
    }

    /// Appends one asset to the open segment, without committing.
    ///
    /// The bytes are on disk after this returns and are **invisible** until
    /// [`Self::commit`]: nothing references them, so a crash here leaves
    /// garbage that the design truncates.
    ///
    /// # Errors
    ///
    /// As [`PackedRecord::new`] and [`Self::append`].
    pub fn put(&mut self, id: AssetId, plain: &[u8]) -> Result<(), ContainerError> {
        self.append(&PackedRecord::new(id, plain)?)
    }

    /// [`Self::put`] for an asset that is packed already.
    ///
    /// # Errors
    ///
    /// - [`FormatError::DeclaredSizeExceedsLimit`] if the stored form is at or
    ///   above [`MAX_STORED_BYTES`].
    /// - [`ContainerError::Io`] for an append failure.
    pub fn append(&mut self, record: &PackedRecord) -> Result<(), ContainerError> {
        let PackedRecord { header, stored } = record;
        let span = record_span(header.stored_len)?;

        self.roll_segment_if_needed(span)?;

        let at = self.write_pos;
        let mut buf = Vec::with_capacity(usize::try_from(span).unwrap_or(0));
        buf.extend_from_slice(&header.to_bytes());
        buf.extend_from_slice(stored);
        let pad = span.saturating_sub(u64::try_from(buf.len()).unwrap_or(u64::MAX));
        buf.resize(
            buf.len().saturating_add(usize::try_from(pad).unwrap_or(0)),
            0,
        );

        self.segment
            .seek(SeekFrom::Start(at.get()))
            .map_err(|e| ContainerError::io("seek segment", &self.segment_path, e))?;
        self.segment
            .write_all(&buf)
            .map_err(|e| ContainerError::io("append record", &self.segment_path, e))?;

        self.write_pos = at
            .checked_add(span)
            .ok_or(FormatError::DeclaredSizeExceedsLimit {
                declared: span,
                limit: MAX_STORED_BYTES,
            })?;
        self.pending_bytes = self.pending_bytes.saturating_add(span);
        self.segment_records = self.segment_records.saturating_add(1);
        self.record_count = self.record_count.saturating_add(1);
        self.pending.push(IndexEntry {
            id: header.id,
            segment: self.segment_id,
            offset: at,
            stored_len: header.stored_len,
            plain_len: header.plain_len,
            codec: header.codec,
            tombstone: false,
        });
        Ok(())
    }

    /// Marks `id` superseded. The bytes stay until compaction reclaims them.
    ///
    /// # Errors
    ///
    /// [`ContainerError::NotFound`] if nothing binds `id`.
    pub fn tombstone(&mut self, id: AssetId) -> Result<(), ContainerError> {
        let mut entry = *self.index.lookup(id).ok_or(ContainerError::NotFound(id))?;
        entry.tombstone = true;
        self.pending.push(entry);
        Ok(())
    }

    /// Advances the open segment's write position without writing bytes.
    ///
    /// **This exists for the >4 GiB round-trip test and for
    /// nothing else.** That test must place a record header past
    /// `0x1_0000_0000` and cannot write four gigabytes to do it, so it makes
    /// the segment sparse and skips a hole. Nothing on any production path
    /// calls this: an ordinary `put` always appends at the high-water mark.
    ///
    /// The hole is below the committed high-water mark once a commit lands, so
    /// recovery keeps it, and [`Container::verify`] is index-driven precisely
    /// so a hole is not mistaken for a missing record.
    ///
    /// # Errors
    ///
    /// - [`FormatError::DeclaredSizeExceedsLimit`] if the offset would
    ///   overflow.
    /// - [`ContainerError::Io`] if the segment cannot be extended.
    pub fn reserve_gap(&mut self, bytes: u64) -> Result<(), ContainerError> {
        let next =
            self.write_pos
                .checked_add(bytes)
                .ok_or(FormatError::DeclaredSizeExceedsLimit {
                    declared: bytes,
                    limit: u64::MAX,
                })?;
        self.segment
            .set_len(next.get())
            .map_err(|e| ContainerError::io("extend segment over a hole", &self.segment_path, e))?;
        self.write_pos = next;
        Ok(())
    }

    /// Runs the four-step commit.
    ///
    /// # Errors
    ///
    /// [`ContainerError::Io`] at any step, or [`FormatError::TooManySegments`]
    /// if the live set has outgrown a superblock slot. Also `Io`, on every
    /// call, once a failed log append could not be rolled back: the writer
    /// must be reopened.
    pub fn commit(&mut self, op: CommitOp) -> Result<(), ContainerError> {
        if self.failed {
            let e = std::io::Error::other("an earlier log append could not be rolled back");
            return Err(ContainerError::io("commit", &self.log_path, e));
        }
        if self.pending.is_empty() {
            return Ok(());
        }
        let started = std::time::Instant::now();

        // Step 2. (Step 1 happened in `put`.)
        self.segment
            .sync_all()
            .map_err(|e| ContainerError::io("fsync segment", &self.segment_path, e))?;

        // Step 3: intent, entries, done -- one fsync for all three.
        self.seq = self.seq.saturating_add(1);
        let gen_before = self.superblock.generation;
        let gen_after = gen_before.saturating_add(1);
        let mut log_buf = LogRecord::Intent(CommitIntent {
            seq: self.seq,
            session: self.superblock.session,
            request: 0,
            job: 0,
            gen_before,
            gen_after,
            blobs: u64::try_from(self.pending.len()).unwrap_or(u64::MAX),
            bytes: self.pending_bytes,
            segment: self.segment_id,
            op: op_discriminant(op),
        })
        .to_bytes();
        for entry in &self.pending {
            log_buf.extend_from_slice(&LogRecord::Entry(*entry).to_bytes());
        }
        log_buf.extend_from_slice(
            &LogRecord::Done(CommitDone {
                seq: self.seq,
                elapsed_us: u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX),
                outcome: 0,
            })
            .to_bytes(),
        );
        if let Err(e) = self.append_log(&log_buf) {
            // Never leave a torn record for the next commit to append behind:
            // replay stops at it and drops every later, published commit.
            let rolled_back = self.log.set_len(self.log_bytes).and_then(|()| {
                self.log.seek(SeekFrom::Start(self.log_bytes))?;
                Ok(())
            });
            if rolled_back.is_err() {
                self.failed = true;
            }
            return Err(e);
        }
        self.log_bytes = self
            .log_bytes
            .saturating_add(u64::try_from(log_buf.len()).unwrap_or(0));

        // Step 4: the commit point.
        let mut next = self.superblock.clone();
        next.generation = gen_after;
        next.open_segment = self.segment_id;
        next.high_water = self.write_pos;
        next.record_count = self.record_count;
        next.clean_shutdown = false;
        next.op = op;
        next.writer_pid = std::process::id();
        next.wall_clock_nanos = unix_nanos();
        next.monotonic_nanos = u64::try_from(started.elapsed().as_nanos()).unwrap_or(0);
        self.write_superblock(&next)?;

        self.index.apply_all(self.pending.drain(..));
        self.index.set_generation(gen_after);
        self.pending_bytes = 0;
        self.superblock = next.clone();
        self.container.publish(next, self.index.clone());
        Ok(())
    }

    /// Appends one commit's log records and `fsync`s the log.
    fn append_log(&mut self, buf: &[u8]) -> Result<(), ContainerError> {
        #[cfg(test)]
        if let Some(keep) = self.torn_log_append.take() {
            let torn = buf.get(..keep).unwrap_or(buf);
            self.log
                .write_all(torn)
                .map_err(|e| ContainerError::io("append index log", &self.log_path, e))?;
            let e = std::io::Error::other("torn append");
            return Err(ContainerError::io("append index log", &self.log_path, e));
        }
        self.log
            .write_all(buf)
            .map_err(|e| ContainerError::io("append index log", &self.log_path, e))?;
        self.log
            .sync_all()
            .map_err(|e| ContainerError::io("fsync index log", &self.log_path, e))
    }

    /// Publishes a fresh `.idx` snapshot and drops the delta log.
    ///
    /// without this, open time degrades: a month of patching produces a log
    /// longer than the index. Called by the writer when the log passes
    /// [`crate::format::log::CHECKPOINT_THRESHOLD_BYTES`], and callable
    /// directly.
    ///
    /// # Errors
    ///
    /// [`ContainerError::Io`] if the new snapshot or log cannot be written.
    pub fn checkpoint(&mut self) -> Result<(), ContainerError> {
        self.commit(CommitOp::Checkpoint)?;
        let generation = self.superblock.generation;
        let index_dir = self.container.root().join("index");

        let mut snapshot = self.index.clone();
        snapshot.set_generation(generation);
        write_and_sync(
            &index_dir.join(index_snapshot_name(generation)),
            &snapshot.to_bytes(),
            "write index snapshot",
        )?;
        let new_log_path = index_dir.join(index_log_name(generation));
        write_and_sync(&new_log_path, &[], "write index log")?;

        let mut next = self.superblock.clone();
        next.generation = next.generation.saturating_add(1);
        next.index_generation = generation;
        next.op = CommitOp::Checkpoint;
        self.write_superblock(&next)?;

        self.log = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&new_log_path)
            .map_err(|e| ContainerError::io("reopen index log", &new_log_path, e))?;
        self.log_path = new_log_path;
        self.log_bytes = 0;
        self.superblock = next.clone();
        self.container.publish(next, self.index.clone());

        // The design's other half, and it runs LAST: after the final `write_superblock`
        // and `publish`, never before, or it would delete the `.idx` this
        // checkpoint just wrote.
        //
        // BOTH slots are read, off disk rather than out of this writer's
        // bookkeeping, because the rule is about what a *reader* can still fall
        // back to and disk is what a reader sees. Immediately after a checkpoint
        // the two hold different index generations -- the commit at `generation`
        // still names the previous one, and `generation + 1` names `generation`
        // -- so a sweep keyed on the published generation alone would delete the
        // index the fallback slot names and the dual superblock would stop being
        // dual. A slot that fails its checksum is not a fallback and is not
        // counted, which is why this asks for the VALID slots rather than both.
        //
        // A superblock that cannot be re-read is not a reason to fail a
        // checkpoint that has already committed: the sweep is skipped and the
        // next one does it.
        let named: Vec<u64> = crate::io::read_whole(&self.container.root().join(SUPERBLOCK_FILE))
            .map_or_default(|bytes| {
                Superblock::valid_slots(&bytes)
                    .iter()
                    .map(|slot| slot.index_generation)
                    .collect()
            });
        self.swept
            .absorb(sweep_index_generations(&index_dir, &named));

        // The reader's half of the design is `read_state`'s retry in
        // `crate::container`. Both halves are required.
        Ok(())
    }

    /// Whether the delta log has grown past the checkpoint threshold.
    #[must_use]
    pub const fn should_checkpoint(&self) -> bool {
        self.log_bytes >= crate::format::log::CHECKPOINT_THRESHOLD_BYTES
    }

    /// Records a graceful close, so the next open knows the previous run did
    /// not crash.
    ///
    /// Consuming, so "I finished" cannot be said twice or said and then
    /// written after.
    ///
    /// # Errors
    ///
    /// [`ContainerError::Io`] if the superblock cannot be written.
    pub fn close(mut self) -> Result<(), ContainerError> {
        self.commit(CommitOp::Stream)?;
        let mut next = self.superblock.clone();
        next.generation = next.generation.saturating_add(1);
        next.clean_shutdown = true;
        self.write_superblock(&next)?;
        self.container.publish(next, self.index.clone());
        Ok(())
    }

    /// Writes the **non-authoritative** slot and `fsync`s.
    ///
    /// Which slot that is follows from the generation: the writer always
    /// overwrites the one holding the *older* generation, and generations are
    /// strictly increasing, so alternating on parity is the same rule with no
    /// read-back. Correctness needs only "at least one slot is intact".
    fn write_superblock(&mut self, next: &Superblock) -> Result<(), ContainerError> {
        let path = self.container.root().join(SUPERBLOCK_FILE);
        let slot = next.to_slot()?;
        let target = usize::try_from(next.generation % 2).unwrap_or(0);
        let at = u64::try_from(target)
            .unwrap_or(0)
            .saturating_mul(u64::try_from(slot.len()).unwrap_or(0));

        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|e| ContainerError::io("open superblock", &path, e))?;
        file.set_len(u64::try_from(SUPERBLOCK_BYTES).unwrap_or(0))
            .map_err(|e| ContainerError::io("size superblock", &path, e))?;
        file.seek(SeekFrom::Start(at))
            .map_err(|e| ContainerError::io("seek superblock", &path, e))?;
        file.write_all(&slot)
            .map_err(|e| ContainerError::io("write superblock", &path, e))?;
        file.sync_all()
            .map_err(|e| ContainerError::io("fsync superblock", &path, e))
    }

    /// Seals the open segment and starts a new one when `span` will not fit.
    fn roll_segment_if_needed(&mut self, span: u64) -> Result<(), ContainerError> {
        let limit = self.container.segment_bytes();
        let end =
            self.write_pos
                .checked_add(span)
                .ok_or(FormatError::DeclaredSizeExceedsLimit {
                    declared: span,
                    limit: MAX_STORED_BYTES,
                })?;
        let trailer_end = end.checked_add_len(SEGMENT_TRAILER_BYTES).ok_or(
            FormatError::DeclaredSizeExceedsLimit {
                declared: span,
                limit: MAX_STORED_BYTES,
            },
        )?;
        if trailer_end.get() <= limit {
            return Ok(());
        }
        if self.write_pos == first_record_offset() {
            // An empty segment that still cannot hold this record. Rolling
            // again would loop forever, so say what is actually wrong: the
            // segment size is smaller than one record needs.
            return Err(FormatError::OutOfBounds {
                what: "record",
                offset: self.write_pos.get(),
                len: span,
                segment: self.segment_id,
                segment_len: limit,
            }
            .into());
        }

        // Seal: the trailer goes at the current write position and the segment
        // becomes immutable forever. Nothing in this crate reopens it
        // for writing.
        let trailer = SegmentTrailer {
            record_count: self.segment_records,
            high_water: self.write_pos,
        };
        self.segment
            .seek(SeekFrom::Start(self.write_pos.get()))
            .map_err(|e| ContainerError::io("seek segment to seal", &self.segment_path, e))?;
        self.segment
            .write_all(&trailer.to_bytes())
            .map_err(|e| ContainerError::io("seal segment", &self.segment_path, e))?;
        self.segment
            .sync_all()
            .map_err(|e| ContainerError::io("fsync sealed segment", &self.segment_path, e))?;

        let next_id = self.segment_id.saturating_add(1);
        let path = self
            .container
            .root()
            .join("heap")
            .join(segment_file_name(next_id));
        write_and_sync(
            &path,
            &SegmentHeader {
                segment_id: next_id,
                created_unix_nanos: unix_nanos(),
            }
            .to_bytes(),
            "create segment",
        )?;
        self.segment = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|e| ContainerError::io("open new segment", &path, e))?;
        self.segment_path = path;
        self.segment_id = next_id;
        self.segment_records = 0;
        self.write_pos = first_record_offset();
        self.superblock.live_segments.push(next_id);
        Ok(())
    }
}

fn op_discriminant(op: CommitOp) -> u8 {
    match op {
        CommitOp::Create => 0,
        CommitOp::Ingest => 1,
        CommitOp::Stream => 2,
        CommitOp::Compact => 3,
        CommitOp::Checkpoint => 4,
        CommitOp::Recover => 5,
    }
}

/// Opens `LOCK` for writing, refusing to share on Windows.
///
/// On Windows `CreateFileW` without `FILE_SHARE_WRITE` is the exclusion, and
/// the OS releases it on process death — which is what makes a stale lock from
/// a crashed writer clear itself while a lock from a *live* one does not. On
/// unix `File::try_lock` is `flock(LOCK_EX|LOCK_NB)`, which the kernel also
/// drops on process death; a held lock is returned as `PermissionDenied`. On
/// Windows a held lock fails with a sharing violation, which std reports as
/// `Uncategorized`; [`lock_is_held`] recognises both.
#[cfg(windows)]
fn open_exclusive(path: &std::path::Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 0x0000_0001;
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
}

#[cfg(not(windows))]
fn open_exclusive(path: &std::path::Path) -> std::io::Result<File> {
    // Not truncated on open: a live writer's pid stays until the lock is ours.
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        Err(std::fs::TryLockError::Error(error)) => return Err(error),
    }
    file.set_len(0)?;
    Ok(file)
}

/// Whether `error` from [`open_exclusive`] means another handle holds `LOCK`.
fn lock_is_held(error: &std::io::Error) -> bool {
    /// Windows' error for an open that another handle's share mode refuses.
    const ERROR_SHARING_VIOLATION: i32 = 32;
    error.kind() == std::io::ErrorKind::PermissionDenied
        || (cfg!(windows) && error.raw_os_error() == Some(ERROR_SHARING_VIOLATION))
}

/// Records the writer's pid so a stale lock can be *diagnosed*.
///
/// The design wants the process start time beside it, because **pids are recycled**
/// and only the pair separates "the writer crashed" from "a stale lock from a
/// process that no longer exists". Reading a start time is a platform query
/// with no admitted dependency, so it is **absent rather than zero-filled**:
/// an always-zero field that reads as populated is worse than a missing one.
fn write_pid(mut lock: &File, path: &std::path::Path) -> Result<(), ContainerError> {
    lock.write_all(format!("pid={}\n", std::process::id()).as_bytes())
        .map_err(|e| ContainerError::io("write lock", path, e))?;
    lock.sync_all()
        .map_err(|e| ContainerError::io("fsync lock", path, e))
}

#[cfg(test)]
mod tests {
    use crate::container::{CommitOp, Container, ContainerOptions};
    use eden_core::AssetId;

    #[test]
    fn a_commit_after_a_torn_log_append_survives_a_reopen() {
        let mut root = std::env::temp_dir();
        root.push(format!("eden-writer-torn-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        Container::create(&root, ContainerOptions::default()).expect("create");
        let (first, second) = (AssetId::from_raw(1), AssetId::from_raw(2));
        {
            let c = Container::open(&root).expect("open");
            let mut w = c.open_writer().expect("writer");
            w.put(first, b"first payload").expect("put");
            // Half an intent record reaches the log, then the append fails.
            w.torn_log_append = Some(40);
            assert!(w.commit(CommitOp::Stream).is_err());
            w.put_and_commit(second, b"second payload")
                .expect("the next commit");
            w.close().expect("close");
        }

        let c = Container::open(&root).expect("reopen");
        assert_eq!(c.read(second).expect("second"), b"second payload");
        assert_eq!(c.read(first).expect("first"), b"first payload");
        let _ = std::fs::remove_dir_all(&root);
    }
}
