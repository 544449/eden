//! The container: create, open, recover, read, verify.
//!
//! **Many lock-free reader processes, exactly one writer process**. A
//! read is: clone the `Arc` (lock held for nanoseconds), binary-search it,
//! clone the segment `Arc` (likewise), `read_exact_at`, verify the XXH3,
//! decompress. **No lock is held during IO, ever**, and no reader blocks
//! another.
//!
//! `RwLock<Arc<_>>` rather than `arc_swap::ArcSwap`: the critical
//! section is a single `Arc::clone`, so contention is nil, and it costs zero
//! dependencies. If a profile ever shows the `RwLock` in a flamegraph,
//! swapping in `arc-swap` is a two-line change — then, not now.
//!
//! # What is not here, and why
//!
//! - **Compaction**: rewriting a segment to reclaim the space behind tombstoned
//!   and superseded blobs. It is a destructive path that deletes **data**, and
//!   is not built.
//!
//!   The sweep below also *deletes files*, but a crash mid-compaction can lose
//!   committed bytes, while a crash mid-sweep leaves an extra file and the next
//!   sweep is idempotent over it (see [`crate::sweep`]).
//!
//!   Without compaction **no segment is ever retired** — `live_segments` only
//!   ever grows — and **tombstoned bytes are never reclaimed**:
//!   [`crate::writer::ContainerWriter::tombstone`] unbinds an id and the payload
//!   stays on disk.
//!
//!   What *is* built is the much smaller thing: removing the index generations a
//!   **checkpoint** superseded, at the end of that checkpoint. See [`crate::sweep`],
//!   which says why that discards no data and compaction would.
//!
//! - **A separate `JOURNAL` ring** for checkpoints, compactions and recoveries. The
//!   *commit* journal is implemented, in the delta log, at zero extra `fsync`s. So
//!   the durable half of every account this module and [`crate::sweep`] emit is a
//!   `tracing` record and nothing else, and a container copied to another machine
//!   for support brings none of it.
//! - **The Darwin `F_FULLFSYNC` shim**. `File::sync_all`
//!   maps to `fsync`, which on Darwin flushes to the drive and permits the
//!   drive to keep the data in its write cache. **This crate makes no power-loss
//!   durability claim on macOS**, and that absence is stated rather than left to be
//!   inferred from the code compiling there.

use crate::error::{ContainerError, FormatError};
use crate::format::codec::decode_into;
use crate::format::index::IndexSnapshot;
use crate::format::log::{index_log_name, index_snapshot_name, replay};
use crate::format::record::{MAX_STORED_BYTES, RECORD_HEADER_BYTES, RecordHeader};
use crate::format::segment::{SEGMENT_HEADER_BYTES_U64, SegmentHeader, segment_file_name};
use crate::format::superblock::{OpKind, SUPERBLOCK_BYTES, Superblock};
use crate::format::{digest128, hash64};
use crate::io::{PositionedFile, read_whole};
use crate::offset::ContainerOffset;
use eden_core::{AssetId, Cursor};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

/// How a container is created.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ContainerOptions {
    /// Segment size, as a power of two.
    ///
    /// 1 GiB is a **guess** and should be set by measuring compaction time and
    /// page-cache behaviour. Every on-disk offset is `u64`, including the
    /// segment-relative ones this would otherwise bound, so measuring it later
    /// cannot break anything.
    pub segment_bytes_log2: u32,
    /// Joins this container's durable journal to the log stream of the process
    /// that wrote it.
    pub session: u64,
}

impl Default for ContainerOptions {
    fn default() -> Self {
        Self {
            segment_bytes_log2: 30, // 1 GiB
            session: 0,
        }
    }
}

/// What recovery did at open, for the caller and for the log.
///
/// Recovery is silent by construction, which is also the hazard. Recovery
/// **discards data**, so it says exactly what it discarded. A user whose
/// downloaded assets vanish because recovery dropped an uncommitted generation,
/// with no evidence left behind, has an uninvestigable bug forever.
///
/// **What a sweep removed is deliberately not here**, and the reason is worth
/// stating because the fields would look natural. A sweep is the *writer's*
/// act: it happens under `LOCK`, in [`crate::writer::ContainerWriter`], where
/// the destructive steps happen — [`Container::open`] reports the truncations, the
/// writer performs them. A reader must never delete anything, so a sweep field on a
/// type every reader constructs would be **permanently zero on every reader**,
/// which `format::superblock`'s module docs already name as worse than an absent
/// field. The sweep's account is [`crate::writer::ContainerWriter::swept`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Recovery {
    /// Which superblock slot was chosen.
    pub slot_chosen: usize,
    /// The previous run did not close cleanly.
    pub unclean_shutdown: bool,
    /// Bytes truncated from the open segment past the committed high-water
    /// mark. Unreferenced garbage, not corruption — nothing could reach them.
    pub segment_orphan_bytes: u64,
    /// Bytes truncated from the delta log's tail.
    pub log_discarded_bytes: u64,
    /// The `seq` of an interrupted commit, if one was found.
    pub intent_without_done: Option<u64>,
}

impl Recovery {
    /// Whether anything at all was discarded or noticed.
    #[must_use]
    pub const fn is_clean(&self) -> bool {
        !self.unclean_shutdown
            && self.segment_orphan_bytes == 0
            && self.log_discarded_bytes == 0
            && self.intent_without_done.is_none()
    }
}

/// The published state one reader sees: a superblock and the index it names.
#[derive(Debug)]
struct State {
    superblock: Superblock,
    index: IndexSnapshot,
}

/// An open container.
#[derive(Debug)]
pub struct Container {
    root: PathBuf,
    segment_bytes: u64,
    state: RwLock<Arc<State>>,
    segments: RwLock<HashMap<u32, Arc<PositionedFile>>>,
    recovery: Recovery,
    /// `open_writer` fails while one is outstanding. Per container rather than
    /// global -- two containers in one process is legitimate, e.g. `eden-cli`
    /// copying one into another.
    pub(crate) writer_outstanding: Arc<std::sync::atomic::AtomicBool>,
    /// The read-only role, classified once, on first
    /// ask ([`Container::is_read_only`]).
    read_only: std::sync::OnceLock<bool>,
    /// Test seam: the next `refresh` stops before it publishes, says so on
    /// the first channel and waits for the second.
    #[cfg(test)]
    refresh_pause:
        std::sync::Mutex<Option<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>>,
}

/// The probe file's name before the pid, the one `EDEN-4503`'s probe uses
/// (`eden_client::setup::profile::probe_writable`).
const WRITE_PROBE_PREFIX: &str = ".eden-write-probe-";

impl Container {
    /// Creates a container at `root`, which must not already hold one.
    ///
    /// Every file is created new, so a container already there, or the
    /// segment of one whose superblock is gone, is refused rather than
    /// truncated. Without a superblock, files that hold no data (what a first
    /// `create` cut short leaves) are replaced.
    ///
    /// # Errors
    ///
    /// - [`ContainerError::RefusedLocation`] if the location is refused.
    /// - [`ContainerError::Io`] if the directories or files cannot be made,
    ///   or one of the files already exists.
    pub fn create(root: &Path, options: ContainerOptions) -> Result<(), ContainerError> {
        crate::location::refuse_if_hostile(root)?;
        let heap = root.join("heap");
        let index = root.join("index");
        for dir in [root, heap.as_path(), index.as_path()] {
            fs::create_dir_all(dir).map_err(|e| ContainerError::io("create directory", dir, e))?;
        }

        let segment_path = heap.join(segment_file_name(1));
        let snapshot_path = index.join(index_snapshot_name(0));
        let log_path = index.join(index_log_name(0));
        let snapshot = IndexSnapshot::default().to_bytes();
        if !root.join(SUPERBLOCK_FILE).exists() {
            clear_unfinished_create(&segment_path, &snapshot_path, &snapshot, &log_path)?;
        }

        let header = SegmentHeader {
            segment_id: 1,
            created_unix_nanos: unix_nanos(),
        };
        create_and_sync(&segment_path, &header.to_bytes(), "create segment")?;
        create_and_sync(&snapshot_path, &snapshot, "create index snapshot")?;
        create_and_sync(&log_path, &[], "create index log")?;

        // The initial generation goes in slot `generation % 2`, the slot the
        // writer treats as authoritative, so the first commit writes the
        // *other* slot and a torn first commit leaves this one intact. The
        // unwritten slot stays zeros: `Superblock::choose` rejects it as
        // BadMagic, which is the correct reading of a slot never written.
        let mut file = vec![0u8; SUPERBLOCK_BYTES];
        let sb = Superblock::initial(options.segment_bytes_log2, options.session);
        let slot = sb.to_slot()?;
        let at = usize::try_from(sb.generation % 2)
            .unwrap_or(0)
            .saturating_mul(slot.len());
        let (_, rest) = file.split_at_mut(at);
        let (target, _) = rest.split_at_mut(slot.len());
        target.copy_from_slice(&slot);
        create_and_sync(&root.join("SUPERBLOCK"), &file, "create superblock")?;

        // The Darwin backup-exclusion xattr is not set: it needs
        // `com.apple.metadata:com_apple_backup_excludeItem`, which has no
        // admitted dependency and no `std` route. Best-effort, so its absence
        // is a gap to close with the Darwin write path, not a failure here.
        Ok(())
    }

    /// Opens the container at `root`, running recovery.
    ///
    /// # Errors
    ///
    /// - [`ContainerError::RefusedLocation`] if the location is refused.
    /// - [`FormatError::NoValidSuperblock`] if neither slot survives.
    /// - [`FormatError::UnsupportedVersion`], refused **in full** before
    ///   anything else is read.
    /// - [`ContainerError::Io`] for a missing or unreadable file.
    pub fn open(root: &Path) -> Result<Arc<Self>, ContainerError> {
        crate::location::refuse_if_hostile(root)?;

        let (superblock, slot_chosen, published) = read_state(root)?;

        let mut recovery = Recovery {
            slot_chosen,
            unclean_shutdown: !superblock.clean_shutdown,
            ..Recovery::default()
        };

        recovery.intent_without_done = published.intent_without_done;
        recovery.log_discarded_bytes = published.log_discarded_bytes;
        let index = published.index;

        // Bytes past the committed high-water mark are a partial record from an
        // interrupted append. Nothing can reach them, because nothing published
        // them -- they are garbage, not corruption.
        let segment_path = root
            .join("heap")
            .join(segment_file_name(superblock.open_segment));
        let segment_len = fs::metadata(&segment_path)
            .map_err(|e| ContainerError::io("stat segment", &segment_path, e))?
            .len();
        recovery.segment_orphan_bytes = segment_len.saturating_sub(superblock.high_water.get());

        if !recovery.is_clean() {
            // Emitted before anything acts on it, and *before* the writer
            // truncates. Recovery is destructive, so the record comes first. The
            // durable half of that -- a `Recovery` record in the JOURNAL ring --
            // is not built; see the module docs. No event above DEBUG carries a
            // full filesystem path, and a container root sits under the user's
            // profile so it usually carries their account name. The path is NOT
            // simply dropped -- two containers in one process is legitimate (see
            // the `writer_outstanding` field), so a recovery report naming no
            // container is harder to act on. `session` is the discriminator: it is
            // a `u64` Eden generated, it joins this container to the log stream of
            // the process that last wrote it, and it is already in hand here. The
            // path follows at DEBUG.
            //
            // **The field is `container.session`, never a bare `session`.**
            // The logs already register `session.id` for
            // the CURRENT process, and this one is the session of the process
            // that LAST WROTE the container -- during a recovery that is by
            // definition a different, usually dead, process. One spelling over
            // two referents loses the distinction at the log layer, and every
            // grep would pass.
            tracing::debug!(
                root = %root.display(),
                container.session = superblock.session,
                "container recovery: the container being recovered"
            );
            tracing::warn!(
                container.session = superblock.session,
                slot_chosen = recovery.slot_chosen,
                unclean_shutdown = recovery.unclean_shutdown,
                segment_orphan_bytes = recovery.segment_orphan_bytes,
                log_discarded_bytes = recovery.log_discarded_bytes,
                intent_without_done = recovery.intent_without_done,
                "container recovery: the previous run did not close cleanly"
            );
        }

        let segment_bytes = 1u64
            .checked_shl(superblock.segment_bytes_log2)
            .unwrap_or(u64::MAX);

        Ok(Arc::new(Self {
            root: root.to_path_buf(),
            segment_bytes,
            state: RwLock::new(Arc::new(State { superblock, index })),
            segments: RwLock::new(HashMap::new()),
            recovery,
            writer_outstanding: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            read_only: std::sync::OnceLock::new(),
            #[cfg(test)]
            refresh_pause: std::sync::Mutex::new(None),
        }))
    }

    /// Whether this container is on storage that takes no writes: the
    /// **read-only role**.
    ///
    /// `EDEN-4503`'s check, on the container directory: create a probe file
    /// (`.eden-write-probe-<pid>-<n>`), then delete it. A permission bit is
    /// never read. A failure of either step is read-only. Asked once per open
    /// container and remembered; [`Container::open_writer`] asks it first and
    /// refuses with [`ContainerError::ReadOnly`].
    ///
    /// **Not run by [`Container::open`]**, so that a reader still writes
    /// nothing: only a caller that wants the writer,
    /// or wants to show the role, makes the probe.
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        *self
            .read_only
            .get_or_init(|| !directory_takes_writes(&self.root))
    }

    /// The container's root directory.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// What recovery found at open. Always present, even when clean.
    #[must_use]
    pub const fn recovery(&self) -> Recovery {
        self.recovery
    }

    /// The generation currently published.
    ///
    /// # Panics
    ///
    /// Never in practice: the lock is only poisoned if a thread panicked while
    /// holding it, and every critical section here is a single `Arc::clone`.
    /// A poisoned lock is recovered rather than propagated — refusing to read
    /// a container because an unrelated thread panicked would turn one bug
    /// into two.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.snapshot().superblock.generation
    }

    /// Live records in the published index.
    #[must_use]
    pub fn len(&self) -> usize {
        self.snapshot()
            .index
            .entries()
            .iter()
            .filter(|e| !e.tombstone)
            .count()
    }

    /// Every live id in the published index, in
    /// index order. An inspection API (a census), like [`Self::index_entry`];
    /// no read path enumerates.
    #[must_use]
    pub fn ids(&self) -> Vec<AssetId> {
        self.snapshot()
            .index
            .entries()
            .iter()
            .filter(|e| !e.tombstone)
            .map(|e| e.id)
            .collect()
    }

    /// Whether the container binds no live asset.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether `id` is bound. A pure index lookup: no IO, microseconds at
    /// worst, which is what `AssetSource::probe`'s contract requires.
    #[must_use]
    pub fn contains(&self, id: AssetId) -> bool {
        self.snapshot().index.lookup(id).is_some()
    }

    /// The live index entry binding `id`: where the bytes are and what they
    /// are.
    ///
    /// An **inspection** API — `eden-cli container ls`, `verify`'s reporting,
    /// and the >4 GiB round-trip test, which has to assert on the offset
    /// itself. Deliberately not on any read path: callers ask for bytes.
    ///
    /// This is the reason [`ContainerOffset`] is public within this crate and
    /// nowhere else. `eden-store` deals in identities and bytes and does not
    /// call this.
    #[must_use]
    pub fn index_entry(&self, id: AssetId) -> Option<crate::format::index::IndexEntry> {
        self.snapshot().index.lookup(id).copied()
    }

    fn snapshot(&self) -> Arc<State> {
        // A poisoned lock means a thread panicked while holding it. The
        // critical section is one `Arc::clone`, so the guarded value cannot be
        // half-updated; recovering is strictly better than propagating.
        Arc::clone(
            &self
                .state
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }

    /// Reads one asset's decompressed payload.
    ///
    /// Both checks the record can make are made, and they are **not the same
    /// check**: the XXH3-64 over the stored bytes detects a bad
    /// disk or a torn write, and the XXH3-128 over the decompressed payload is
    /// the content digest and detects the wrong asset.
    /// Neither is cryptographic and neither is a trust boundary.
    ///
    /// # Errors
    ///
    /// - [`ContainerError::NotFound`] if no live entry binds `id`.
    /// - [`FormatError::RecordIndexDisagreement`] if the record header and the
    ///   index disagree — the duplication is deliberate, so a disagreement is a
    ///   signal, never something to resolve by preferring one side.
    /// - [`FormatError::ChecksumMismatch`] / [`FormatError::ContentDigestMismatch`].
    /// - [`ContainerError::Io`] for a read failure.
    pub fn read(&self, id: AssetId) -> Result<Vec<u8>, ContainerError> {
        let state = self.snapshot();
        let entry = *state.index.lookup(id).ok_or(ContainerError::NotFound(id))?;
        drop(state);

        let segment = self.segment(entry.segment)?;
        let (header, stored) = read_record(&segment, entry.offset, entry.stored_len)?;

        if header.id != entry.id {
            return Err(FormatError::RecordIndexDisagreement {
                offset: entry.offset.get(),
                field: "id",
            }
            .into());
        }
        if header.stored_len != entry.stored_len {
            return Err(FormatError::RecordIndexDisagreement {
                offset: entry.offset.get(),
                field: "stored_len",
            }
            .into());
        }
        if header.plain_len != entry.plain_len {
            return Err(FormatError::RecordIndexDisagreement {
                offset: entry.offset.get(),
                field: "plain_len",
            }
            .into());
        }
        if header.codec != entry.codec {
            return Err(FormatError::RecordIndexDisagreement {
                offset: entry.offset.get(),
                field: "codec",
            }
            .into());
        }

        let computed = hash64(&stored);
        if computed != header.stored_hash {
            return Err(FormatError::ChecksumMismatch {
                structure: "record",
                stored: header.stored_hash,
                computed,
            }
            .into());
        }

        // The destination is sized from the index -- which Eden wrote and
        // checksummed -- before a single stored byte is read. No decoder here
        // grows a buffer in response to input.
        let plain_len = usize::try_from(header.plain_len).unwrap_or(usize::MAX);
        let mut out = vec![0u8; plain_len];
        decode_into(header.codec, &stored, &mut out)?;

        let digest = digest128(&out);
        if digest != header.content_digest {
            return Err(FormatError::ContentDigestMismatch {
                id,
                stored: header.content_digest,
                computed: digest,
            }
            .into());
        }
        Ok(out)
    }

    /// Walks every live index entry, re-reads its record and recomputes both
    /// hashes.
    ///
    /// This is the offline repair path and **the reference the crash-recovery
    /// property tests need**. It is index-driven rather than a linear
    /// heap scan on purpose: a segment may legitimately contain a hole (see
    /// [`crate::writer::ContainerWriter::reserve_gap`]) and unreferenced
    /// garbage below the high-water mark, neither of which is a fault.
    ///
    /// # Errors
    ///
    /// The first fault found, exactly as [`Self::read`] would report it.
    pub fn verify(&self) -> Result<VerifyReport, ContainerError> {
        let state = self.snapshot();
        let mut report = VerifyReport::default();
        for entry in state.index.entries() {
            if entry.tombstone {
                report.tombstones = report.tombstones.saturating_add(1);
                continue;
            }
            if !state.superblock.live_segments.contains(&entry.segment) {
                return Err(FormatError::UnknownSegment {
                    segment: entry.segment,
                }
                .into());
            }
            let bytes = self.read(entry.id)?;
            report.records = report.records.saturating_add(1);
            report.plain_bytes = report
                .plain_bytes
                .saturating_add(u64::try_from(bytes.len()).unwrap_or(u64::MAX));
            report.stored_bytes = report
                .stored_bytes
                .saturating_add(u64::from(entry.stored_len));
        }
        Ok(report)
    }

    /// Opens (or reuses) a segment's read handle.
    fn segment(&self, id: u32) -> Result<Arc<PositionedFile>, ContainerError> {
        if let Some(found) = self
            .segments
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&id)
        {
            return Ok(Arc::clone(found));
        }
        let path = self.root.join("heap").join(segment_file_name(id));
        let file = Arc::new(PositionedFile::open(&path)?);
        self.segments
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(id, Arc::clone(&file));
        Ok(file)
    }

    /// Segment size this container was created with.
    #[must_use]
    pub const fn segment_bytes(&self) -> u64 {
        self.segment_bytes
    }

    /// Re-reads the published state from disk.
    ///
    /// Returns whether the generation advanced. [`Self::open`] reads the state once;
    /// without this a reader process's view stays frozen at the instant it opened
    /// while the writer goes on committing.
    ///
    /// **Safe against a live writer.** The superblock is two checksummed slots
    /// written alternately, so a concurrent read either sees the old slot or the
    /// new one and never a torn mixture; the index generation and delta log a
    /// superblock names are immutable once published, and a checkpoint keeps
    /// **both** generations the superblock's two slots name plus
    /// [`crate::sweep::GENERATIONS_KEPT`] below the lower of them — four in all,
    /// not `GENERATIONS_KEPT` ([`ContainerWriter::checkpoint`]); and a delta log
    /// caught mid-append replays to its last complete commit, which is what
    /// [`replay`] already does at open. A generation that goes anyway is absorbed
    /// by `read_state`'s retry, which re-reads the superblock and distinguishes a
    /// concurrent checkpoint from a missing file. No lock is taken, and none is
    /// needed.
    ///
    /// **What it costs.** A 1 KiB superblock read when nothing has changed —
    /// which is the common case and the reason for the early return — and a
    /// full index-snapshot parse (~4.8 MB) plus a log replay when it has.
    /// That is far too expensive to put on a per-asset miss path, so **when**
    /// to call it is the caller's policy and deliberately not decided here.
    ///
    /// A generation that has not moved forward is not adopted: a reader must
    /// never replace a newer view with an older one, and going backwards is
    /// the only way that could happen.
    ///
    /// The writer does not need this — it publishes its own commits — and
    /// this is not a substitute for anything it does.
    ///
    /// # Errors
    ///
    /// As [`Self::open`], minus the location check: the superblock, the index
    /// generation or the log being unreadable.
    ///
    /// [`ContainerWriter::checkpoint`]: crate::writer::ContainerWriter::checkpoint
    pub fn refresh(&self) -> Result<bool, ContainerError> {
        // The cheap half first: a 1 KiB read that answers the common case
        // without parsing a 4.8 MB snapshot.
        let sb_bytes = read_whole(&self.root.join(SUPERBLOCK_FILE))?;
        let (superblock, _slot) = Superblock::choose(&sb_bytes)?;
        if superblock.generation <= self.snapshot().superblock.generation {
            return Ok(false);
        }
        // Then the same read `open` does, retry and all -- the superblock read
        // above is deliberately not reused, because a retry that reuses the
        // superblock it already has is not a retry.
        let (superblock, _slot, published) = read_state(&self.root)?;
        #[cfg(test)]
        self.pause_before_publish();
        Ok(self.publish_if_newer(superblock, published.index))
    }

    /// Replaces the published state if `superblock` is newer, comparing and
    /// replacing under one write lock so two refreshes cannot interleave.
    /// Returns whether it did.
    fn publish_if_newer(&self, superblock: Superblock, index: IndexSnapshot) -> bool {
        let mut guard = self
            .state
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if superblock.generation <= guard.superblock.generation {
            return false;
        }
        *guard = Arc::new(State { superblock, index });
        true
    }

    /// [`Self::refresh`]'s test seam: waits here once if a test asked.
    #[cfg(test)]
    fn pause_before_publish(&self) {
        let pause = self
            .refresh_pause
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some((reached, go)) = pause {
            let _ = reached.send(());
            let _ = go.recv();
        }
    }

    /// Replaces the published state. Called by the writer after a commit.
    pub(crate) fn publish(&self, superblock: Superblock, index: IndexSnapshot) {
        let mut guard = self
            .state
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = Arc::new(State { superblock, index });
    }

    /// The published superblock, cloned.
    pub(crate) fn superblock(&self) -> Superblock {
        self.snapshot().superblock.clone()
    }

    /// The published index, cloned. Only the writer does this, once per
    /// writer, so the 4.8 MB copy is not on any hot path.
    pub(crate) fn index_clone(&self) -> IndexSnapshot {
        self.snapshot().index.clone()
    }
}

/// The published state built from the files a superblock names.
///
/// Shared by [`Container::open`] and [`Container::refresh`] because they build
/// the *same* state from the *same* files: a second copy of this sequence is
/// how a reader that refreshes and a reader that reopens would come to
/// disagree about what the container holds.
struct Published {
    index: IndexSnapshot,
    /// the `seq` of a commit that began and never finished.
    intent_without_done: Option<u64>,
    /// bytes discarded from the delta log's tail.
    log_discarded_bytes: u64,
}

/// The `op` tag on a read of a file the superblock named, so [`read_state`]
/// can tell the checkpoint race from an ordinary IO failure. One canonical copy: it is
/// a pattern in one place and a value in the other.
const INDEX_GENERATION_OP: &str = "read index generation";

/// How many times a reader may re-read the superblock and try again.
///
/// **A liveness guard.** The count decides nothing about correctness —
/// [`read_state`]'s *discrimination* does, and it gives up after one attempt when the
/// generation has not moved. This exists only so a writer checkpointing in a tight
/// loop cannot spin a reader forever, and hitting it is
/// [`ContainerError::GenerationChurn`], a **distinct** diagnostic from the corruption
/// case.
const READ_ATTEMPTS: u32 = 4;

/// Reads a file the superblock named, tagged so a vanished one is
/// recognisable.
fn read_index_file(path: &Path) -> Result<Vec<u8>, ContainerError> {
    fs::read(path).map_err(|e| ContainerError::io(INDEX_GENERATION_OP, path, e))
}

/// Whether `err` is a file the superblock named having gone missing.
///
/// **`NotFound` is what Windows on NTFS produces, and `PermissionDenied` is a
/// deliberate fallback.** `remove_file` succeeds against a live `File::open`
/// handle — Rust std sets `FILE_SHARE_DELETE` — the name unlinks
/// **immediately** (`Path::exists` is `false` at once), and a fresh open
/// returns `NotFound` (os error 2). It is **not** delete-pending.
///
/// `PermissionDenied` is matched anyway. Assumed: pre-1709 Windows, SMB and
/// non-NTFS volumes fall back to delete-pending semantics, where the name
/// survives and a re-open fails with `ACCESS_DENIED` instead.
///
/// A genuine permission fault is discriminated by the superblock comparison in
/// [`read_state`], which returns it unchanged the moment the generation has not
/// advanced.
fn is_vanished_generation(err: &ContainerError) -> bool {
    match err {
        ContainerError::Io {
            op: INDEX_GENERATION_OP,
            source,
            ..
        } => matches!(
            source.kind(),
            std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
        ),
        _ => false,
    }
}

/// Reads the superblock and the state it names.
///
/// The retry **discriminates rather than counts**. On a file the superblock
/// named having vanished, the superblock is re-read and its generation
/// compared:
///
/// - **advanced** — a concurrent checkpoint explains the disappearance, and the
///   new superblock names files that exist. Retry with it.
/// - **unchanged** — nothing was published, so the file is genuinely gone.
///   The other valid slot, if it is older and its files read, is adopted
///   instead; otherwise **error immediately**, naming the path and the
///   generation. This is corruption and it should say so, not burn a retry
///   budget looking less certain than it is.
///
/// There is deliberately **no sleep**. The fix is re-reading the superblock, not
/// waiting: sleeping would only delay a read that can already succeed, and would not
/// help at all when the container really is missing a file. It is also what makes the
/// loop deterministically testable.
///
/// The loop lives here **once**, shared by [`Container::open`] and
/// [`Container::refresh`]. [`read_published`]'s own docs say a second copy of
/// that sequence is how a refreshing reader and a reopening reader come to
/// disagree about what the container holds; the same reasoning applies one
/// level up, to the retry around it.
fn read_state(root: &Path) -> Result<(Superblock, usize, Published), ContainerError> {
    let mut attempts: u32 = 0;
    loop {
        attempts = attempts.saturating_add(1);
        let sb_bytes = read_whole(&root.join(SUPERBLOCK_FILE))?;
        let (superblock, slot) = Superblock::choose(&sb_bytes)?;
        let error = match read_published(root, &superblock) {
            Ok(published) => return Ok((superblock, slot, published)),
            Err(e) if is_vanished_generation(&e) => e,
            Err(e) => return Err(e),
        };

        // The discrimination. Nothing else in this function decides anything.
        let retry_bytes = read_whole(&root.join(SUPERBLOCK_FILE))?;
        let (retry_superblock, _) = Superblock::choose(&retry_bytes)?;
        match discriminate(attempts, superblock.generation, retry_superblock.generation) {
            Verdict::Gone => {
                // A crash can leave the newer slot durable and a file it names
                // missing. The older valid slot names an earlier generation:
                // adopt it if its files are all there.
                let older = Superblock::valid_slots(&sb_bytes)
                    .into_iter()
                    .find(|other| other.generation < superblock.generation);
                if let Some(older) = older
                    && let Ok(published) = read_published(root, &older)
                {
                    tracing::warn!(
                        generation.missing = superblock.generation,
                        generation.adopted = older.generation,
                        "a superblock names a missing index generation; the other slot was used"
                    );
                    return Ok((older, slot ^ 1, published));
                }
                return Err(error);
            }
            Verdict::Churn => return Err(ContainerError::GenerationChurn { attempts }),
            Verdict::Retry => tracing::debug!(
                attempts,
                generation.stale = superblock.generation,
                generation.published = retry_superblock.generation,
                "an index generation was superseded mid-open; retrying against the new superblock"
            ),
        }
    }
}

/// What `read_state` does after a named file turned out to be missing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Verdict {
    /// A checkpoint published while we read. The new superblock names files
    /// that exist.
    Retry,
    /// Nothing was published, so the file is genuinely absent.
    Gone,
    /// A checkpoint published every time. Liveness, not corruption.
    Churn,
}

/// The retry contract, as a decision over three numbers and nothing else.
///
/// Extracted so it can be tested exhaustively without a concurrent writer: the
/// *interesting* branch is the one that needs a checkpoint to land between two
/// superblock reads, which is precisely what a test cannot schedule.
const fn discriminate(attempts: u32, stale: u64, published: u64) -> Verdict {
    if published <= stale {
        // The order matters and is not arbitrary: corruption is reported even
        // on the last attempt, so the churn diagnostic can never mask a
        // genuinely missing file.
        Verdict::Gone
    } else if attempts >= READ_ATTEMPTS {
        Verdict::Churn
    } else {
        Verdict::Retry
    }
}

/// Reads the index generation and delta log `superblock` names, and replays
/// one onto the other.
fn read_published(root: &Path, superblock: &Superblock) -> Result<Published, ContainerError> {
    let index_dir = root.join("index");
    let snapshot_bytes =
        read_index_file(&index_dir.join(index_snapshot_name(superblock.index_generation)))?;
    let mut index = IndexSnapshot::parse(&snapshot_bytes)?;

    let log_path = index_dir.join(index_log_name(superblock.index_generation));
    let log_bytes = read_index_file(&log_path)?;
    let replayed = replay(&log_bytes, superblock.generation);
    let log_discarded_bytes = u64::try_from(log_bytes.len())
        .unwrap_or(u64::MAX)
        .saturating_sub(replayed.committed_bytes);
    index.apply_all(replayed.entries);
    index.set_generation(superblock.generation);

    Ok(Published {
        index,
        intent_without_done: replayed.intent_without_done,
        log_discarded_bytes,
    })
}

/// What [`Container::verify`] found.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct VerifyReport {
    /// Live records read back and checked.
    pub records: u64,
    /// Entries skipped because they are tombstoned.
    pub tombstones: u64,
    /// Total decompressed bytes.
    pub plain_bytes: u64,
    /// Total stored bytes.
    pub stored_bytes: u64,
}

/// Reads a record header and its stored bytes at `offset`.
fn read_record(
    segment: &PositionedFile,
    offset: ContainerOffset,
    stored_len: u32,
) -> Result<(RecordHeader, Vec<u8>), ContainerError> {
    let segment_len = segment.len()?;
    let header_end =
        offset
            .checked_add_len(RECORD_HEADER_BYTES)
            .ok_or(FormatError::OutOfBounds {
                what: "record header",
                offset: offset.get(),
                len: u64::try_from(RECORD_HEADER_BYTES).unwrap_or(u64::MAX),
                segment: 0,
                segment_len,
            })?;
    if header_end.get() > segment_len || offset.get() < SEGMENT_HEADER_BYTES_U64 {
        return Err(FormatError::OutOfBounds {
            what: "record header",
            offset: offset.get(),
            len: u64::try_from(RECORD_HEADER_BYTES).unwrap_or(u64::MAX),
            segment: 0,
            segment_len,
        }
        .into());
    }
    if u64::from(stored_len) >= MAX_STORED_BYTES {
        return Err(FormatError::DeclaredSizeExceedsLimit {
            declared: u64::from(stored_len),
            limit: MAX_STORED_BYTES,
        }
        .into());
    }
    let payload_end =
        header_end
            .checked_add(u64::from(stored_len))
            .ok_or(FormatError::OutOfBounds {
                what: "payload",
                offset: header_end.get(),
                len: u64::from(stored_len),
                segment: 0,
                segment_len,
            })?;
    if payload_end.get() > segment_len {
        return Err(FormatError::OutOfBounds {
            what: "payload",
            offset: header_end.get(),
            len: u64::from(stored_len),
            segment: 0,
            segment_len,
        }
        .into());
    }

    let mut header_bytes = [0u8; RECORD_HEADER_BYTES];
    segment.read_exact_at(&mut header_bytes, offset)?;
    let header = RecordHeader::parse(&mut Cursor::new(&header_bytes))?;

    let mut stored = vec![0u8; usize::try_from(stored_len).unwrap_or(usize::MAX)];
    segment.read_exact_at(&mut stored, header_end)?;
    Ok((header, stored))
}

/// Writes a whole file and `fsync`s it.
pub(crate) fn write_and_sync(
    path: &Path,
    bytes: &[u8],
    op: &'static str,
) -> Result<(), ContainerError> {
    use std::io::Write;
    let mut file = fs::File::create(path).map_err(|e| ContainerError::io(op, path, e))?;
    file.write_all(bytes)
        .map_err(|e| ContainerError::io(op, path, e))?;
    file.sync_all().map_err(|e| ContainerError::io(op, path, e))
}

/// Removes what a first [`Container::create`] cut short left behind, when none
/// of it holds data: a segment no longer than its header, a prefix of the
/// empty index snapshot, an empty log. If any file holds more, nothing is
/// removed and `create` refuses it.
fn clear_unfinished_create(
    segment: &Path,
    snapshot: &Path,
    empty_snapshot: &[u8],
    log: &Path,
) -> Result<(), ContainerError> {
    let len = |path: &Path| match fs::metadata(path) {
        Ok(meta) => Ok(Some(meta.len())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(ContainerError::io("stat an unfinished create", path, e)),
    };
    let empty_len = u64::try_from(empty_snapshot.len()).unwrap_or(0);
    let segment_empty = len(segment)?.is_none_or(|n| n <= SEGMENT_HEADER_BYTES_U64);
    let log_empty = len(log)?.is_none_or(|n| n == 0);
    let snapshot_empty = match len(snapshot)? {
        None => true,
        Some(n) if n <= empty_len => {
            fs::read(snapshot).is_ok_and(|bytes| empty_snapshot.starts_with(&bytes))
        }
        Some(_) => false,
    };
    if !(segment_empty && log_empty && snapshot_empty) {
        return Ok(());
    }
    for path in [segment, snapshot, log] {
        if let Err(e) = fs::remove_file(path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(ContainerError::io("remove an unfinished create", path, e));
        }
    }
    Ok(())
}

/// Writes a new file and `fsync`s it; refuses one that already exists.
fn create_and_sync(path: &Path, bytes: &[u8], op: &'static str) -> Result<(), ContainerError> {
    use std::io::Write;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| ContainerError::io(op, path, e))?;
    file.write_all(bytes)
        .map_err(|e| ContainerError::io(op, path, e))?;
    file.sync_all().map_err(|e| ContainerError::io(op, path, e))
}

/// [`Container::is_read_only`]'s probe: whether a file can be created in
/// `root` and then deleted. The counter keeps two probes in one process (two
/// containers, or two opens of one) from colliding on a name, which
/// `create_new` would read as read-only.
fn directory_takes_writes(root: &Path) -> bool {
    use std::sync::atomic::{AtomicU64, Ordering};
    static PROBES: AtomicU64 = AtomicU64::new(0);
    let probe = root.join(format!(
        "{WRITE_PROBE_PREFIX}{}-{}",
        std::process::id(),
        PROBES.fetch_add(1, Ordering::Relaxed)
    ));
    let created = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe);
    match created {
        Ok(file) => {
            drop(file);
            fs::remove_file(&probe).is_ok()
        }
        Err(_) => false,
    }
}

/// Nanoseconds since the Unix epoch, saturating.
pub(crate) fn unix_nanos() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
}

/// A segment's first writable offset.
pub(crate) const fn first_record_offset() -> ContainerOffset {
    ContainerOffset::new(SEGMENT_HEADER_BYTES_U64)
}

/// The superblock's file name. A constant so the writer and the reader cannot
/// disagree about it.
pub(crate) const SUPERBLOCK_FILE: &str = "SUPERBLOCK";

/// The writer-exclusion lock file's name.
pub(crate) const LOCK_FILE: &str = "LOCK";

/// [`OpKind`] re-export for the writer's commit records.
pub(crate) type CommitOp = OpKind;

#[cfg(test)]
mod tests {
    use super::{
        INDEX_GENERATION_OP, READ_ATTEMPTS, Verdict, discriminate, is_vanished_generation,
    };
    use crate::error::{ContainerError, FormatError};
    use std::io;

    /// Two refreshes of one reader race: the first reads generation 2 and is
    /// held before it publishes, the second reads and publishes 3, then the
    /// first goes on. Fails if the first's publish replaces 3 with 2.
    #[test]
    fn a_held_refresh_never_publishes_an_older_generation() {
        use super::{Container, ContainerOptions};
        use eden_core::AssetId;
        let mut root = std::env::temp_dir();
        root.push(format!(
            "eden-container-refresh-race-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        Container::create(&root, ContainerOptions::default()).expect("create");
        let reader = Container::open(&root).expect("reader");
        let writing = Container::open(&root).expect("writer's handle");
        let mut w = writing.open_writer().expect("writer");
        w.put_and_commit(AssetId::from_raw(1), b"one")
            .expect("commit");

        let (reached_tx, reached) = std::sync::mpsc::channel();
        let (go, go_rx) = std::sync::mpsc::channel();
        *reader.refresh_pause.lock().expect("seam") = Some((reached_tx, go_rx));
        let held = {
            let reader = std::sync::Arc::clone(&reader);
            std::thread::spawn(move || reader.refresh())
        };
        reached
            .recv()
            .expect("the first refresh reached its publish");
        w.put_and_commit(AssetId::from_raw(2), b"two")
            .expect("commit");
        assert!(reader.refresh().expect("the second refresh"));
        let newest = reader.generation();
        go.send(()).expect("release the first refresh");
        held.join().expect("join").expect("the first refresh");
        assert_eq!(reader.generation(), newest);
        drop(w);
        let _ = std::fs::remove_dir_all(&root);
    }

    fn vanished(kind: io::ErrorKind) -> ContainerError {
        ContainerError::io(INDEX_GENERATION_OP, "index/0000000001.idx", kind.into())
    }

    /// The retry **discriminates** rather than counts, so nothing here
    /// asserts a call count: a call-count assertion over a loop whose exit is
    /// decided by a comparison asserts the liveness guard and never the rule.
    /// [`discriminate`] is the rule, and it is total over three numbers.
    #[test]
    fn a_missing_file_is_retried_only_when_the_generation_advanced() {
        for (attempts, stale, published, verdict) in [
            // The race: the superblock we read named a generation the writer
            // has since swept, and the new one names files that exist.
            (1, 5, 6, Verdict::Retry),
            (READ_ATTEMPTS - 1, 5, 9, Verdict::Retry),
            // Nothing was published, so nothing can have swept the file:
            // corruption, at once, without consuming a retry.
            (1, 5, 5, Verdict::Gone),
            // A superblock that went BACKWARDS is not a checkpoint either.
            (1, 5, 4, Verdict::Gone),
            // On the last attempt corruption still outranks churn.
            (READ_ATTEMPTS, 5, 5, Verdict::Gone),
            // Every attempt saw a fresh generation: the file may be healthy
            // and the reader simply cannot win the race.
            (READ_ATTEMPTS, 5, 6, Verdict::Churn),
            (READ_ATTEMPTS + 1, 5, 6, Verdict::Churn),
        ] {
            assert_eq!(
                discriminate(attempts, stale, published),
                verdict,
                "attempt {attempts}, generation {stale} then {published}"
            );
        }
    }

    /// Retrying a corrupt snapshot four times turns one clear diagnosis into
    /// four reads and the same diagnosis.
    #[test]
    fn only_the_two_vanish_kinds_are_the_race() {
        // `NotFound` is the behaviour on NTFS; the `PermissionDenied` arm is
        // the delete-pending fallback — see `is_vanished_generation`'s own
        // docs.
        assert!(is_vanished_generation(&vanished(io::ErrorKind::NotFound)));
        assert!(is_vanished_generation(&vanished(
            io::ErrorKind::PermissionDenied
        )));
        for error in [
            ContainerError::Format(FormatError::NoValidSuperblock {
                slot0: crate::error::SlotRejection::BadMagic,
                slot1: crate::error::SlotRejection::BadMagic,
            }),
            // A missing file, but not one the superblock named: a segment.
            ContainerError::io(
                "open",
                "heap/0000000001.seg",
                io::ErrorKind::NotFound.into(),
            ),
            // The right op, the wrong reason: a bad disk is not a race.
            ContainerError::io(
                INDEX_GENERATION_OP,
                "index/0000000001.idx",
                io::ErrorKind::InvalidData.into(),
            ),
        ] {
            assert!(!is_vanished_generation(&error), "{error:?}");
        }
    }
}
