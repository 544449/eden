//! A retail archive behind [`AssetSource`]: no container, no network.
//!
//! # Why it exists, and it is not convenience
//!
//! **The game's file service does not serve the head stream, to anyone.**
//! An archive file id names a directory record with several MFT streams, the
//! service answers with **stream 0**, and the runtime form lives in the
//! **head** stream — 2, for every pregame model. The wire has no stream field,
//! and the dependency table is the identity for these ids. So a container built
//! by `-image` holds stream 0, while one built by
//! [`eden_container::ingest_legacy_archive`] holds the head.
//!
//! **This is the only chain that serves MAPS. Models and skeletons expand from
//! stream 0.** `eden-client`'s `geometry::fetch_runtime_form` expands a
//! model's `0x0BB8` and a skeleton file's `0x0BB9` itself. A map's stream 0 is
//! the stage-1 container that the client's map bloat step expands, and Eden has
//! no port of it, so a map from any other chain has no terrain, props or
//! foliage. The expansion is `eden-client`'s and not this crate's, because
//! storage may not carry asset semantics (the crate boundaries).
//!
//! Ingest is the *bulk* answer and it builds a whole container from a 4.2 GB
//! archive. **This is the per-asset answer**: the same head-stream bytes under
//! the same `AssetId`, read on demand, with no container built and nothing
//! persisted.
//!
//! # What it is not
//!
//! - **Not a substitute for the container.** Nothing is cached, so a second
//!   request re-reads and re-decompresses. It is a development and
//!   demonstration source.
//! - **Not a network source.** It requires the game installed locally. A
//!   machine without the archive cannot use it, and that is the honest shape:
//!   Eden cannot obtain a drawable map over the network today, and a source
//!   that pretended otherwise would hide the finding above.
//! - **Not a writer.** [`crate::AssetStore`] is a separate trait for the
//!   reason `source.rs` gives.
//!
//! # Concurrency
//!
//! [`AssetSource::fetch`] takes `&self` and must be safe to call from many
//! threads. [`LegacyArchive::read_head_raw`] takes `&mut self` — it seeks — so
//! the archive lives behind a [`Mutex`] and reads serialise. That is a real
//! cost and it is stated rather than hidden: this source is a **serial reader**
//! and will not overlap IO the way [`crate::LocalContainerSource`] does over
//! its pool. For the ~30 assets a pregame scene needs it does not matter; for
//! anything bulk, use ingest and the container. **The decompression is not
//! serialised**: the lock covers the read and its CRC, and the
//! extent decodes after the guard drops, so callers fetching on several
//! threads (a map's prop models) decode side by side.
//!
//! # Integrity
//!
//! [`Verification::Independent`]. The legacy reader verifies each extent
//! against the CRC-32 the **archive** recorded, which Eden did not supply and
//! the peer serving it did not either — the same standing as a container read
//! and stronger than the wire's `SelfAttested`.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::SyncSender;

use eden_container::legacy::{LegacyArchive, LegacyError};
use eden_core::AssetId;

use crate::asset::{Asset, Completion, FetchRequest, Presence, Provenance, Verification};
use crate::error::StoreError;
use crate::source::{AssetSource, BoxFuture, ready};

/// This source's name in diagnostics and errors.
const NAME: &str = "gw-dat";

/// A retail archive, opened once and read per asset.
pub struct LegacyArchiveSource {
    /// `&mut self` on every read, so reads serialise. See the module docs.
    archive: Mutex<LegacyArchive<std::fs::File>>,
    /// Where it was opened from, for diagnostics only.
    path: PathBuf,
    /// Every file id the directory names, for [`AssetSource::probe`].
    ///
    /// A `Vec` rather than a set: it is built sorted from the directory and
    /// answered by binary search, which is what keeps `probe` inside the
    /// trait's "microseconds, no IO" budget without a hash allocation per
    /// entry. Retail holds ~176k ids, so this is ~700 KiB.
    ids: Vec<u32>,
}

impl std::fmt::Debug for LegacyArchiveSource {
    /// Hand-written because [`LegacyArchive`] behind a [`Mutex`] would print
    /// the whole MFT, and because the path is a user-profile path — those stay
    /// out of anything above `DEBUG`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LegacyArchiveSource")
            .field("ids", &self.ids.len())
            .finish_non_exhaustive()
    }
}

impl LegacyArchiveSource {
    /// Opens the archive at `path` and indexes its directory.
    ///
    /// Reads the header, MFT and directory once; no payload is read here.
    ///
    /// # Errors
    ///
    /// [`StoreError::Legacy`] if the file cannot be opened or its
    /// header/MFT/directory will not parse. **A locked archive is this error
    /// too** — the retail client opens the archive with a share mode that excludes
    /// readers (Windows error 32), so "the game is running" surfaces here
    /// rather than at the first fetch.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        let archive = LegacyArchive::open_path(path).map_err(legacy_err)?;
        let mut ids: Vec<u32> = archive.directory_records().map(|r| r.file_id).collect();
        ids.sort_unstable();
        ids.dedup();
        // An archive path is a user-profile path and does not
        // survive above DEBUG. The id count is the discriminator that remains,
        // and it identifies which archive far more usefully than the directory
        // does.
        tracing::debug!(source = NAME, path = %path.display(), "opened a retail archive");
        tracing::info!(
            source = NAME,
            file_ids = ids.len(),
            "retail archive indexed"
        );
        Ok(Self {
            archive: Mutex::new(archive),
            path: path.to_path_buf(),
            ids,
        })
    }

    /// Where this source was opened from.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// How many distinct file ids the directory names.
    #[must_use]
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Whether the directory names no ids at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Every file id the directory names, ascending (the
    /// `texmod scan` walk over the whole archive).
    #[must_use]
    pub fn file_ids(&self) -> &[u32] {
        &self.ids
    }

    /// The MFT entries marked used: one of the three things that identify an
    /// archive (an archive is not identified by its byte
    /// size); part of the explorer's map-sweep cache key.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] when a previous reader panicked holding
    /// the archive.
    pub fn used_slots(&self) -> Result<u64, StoreError> {
        let archive = self
            .archive
            .lock()
            .map_err(|_| StoreError::Unavailable { origin: NAME })?;
        Ok(archive.stats().used_entries)
    }

    /// Reads `id` in the form the file service serves it: **stream 0**, the
    /// download form (see the module docs), rather than the head stream
    /// [`AssetSource::fetch`] answers with.
    ///
    /// For what the head form drops: a model's `0x0FA3` / `0x0FAA` UI
    /// impostor chunks are in stream 0 and not in the head (item models such as
    /// 9380: head 2 is `0x0FA0` with neither).
    ///
    /// # Errors
    ///
    /// As [`AssetSource::fetch`]; [`StoreError::NotFound`] also when the
    /// file has no stream 0.
    pub fn read_download_form(&self, id: AssetId) -> Result<Asset, StoreError> {
        /// The stream the file service serves.
        const DOWNLOAD_STREAM: u16 = 0;
        self.read_stream(id, DOWNLOAD_STREAM)
    }

    /// Every file id the directory names, ordered by its head stream's
    /// on-disk offset (ties by id): the order a whole-archive walk reads in
    /// one forward pass rather than ~171k random seeks, as ingest's
    /// `walk_plan` does. An id whose head entry is missing sorts last.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] when a previous reader panicked holding
    /// the archive.
    pub fn file_ids_by_offset(&self) -> Result<Vec<u32>, StoreError> {
        let archive = self
            .archive
            .lock()
            .map_err(|_| StoreError::Unavailable { origin: NAME })?;
        let mut ids = self.ids.clone();
        ids.sort_by_key(|&file_id| {
            archive
                .find_mft_index(file_id)
                .and_then(|index| archive.entry(index))
                .map_or(u64::MAX, |entry| entry.offset)
        });
        Ok(ids)
    }

    /// The first `len` bytes of `id`'s head-stream plaintext (all of it when
    /// shorter): what [`AssetSource::fetch`] answers, decoded only as far as
    /// those bytes (the map sweep tests five bytes of every
    /// file). The lock is held for the read alone.
    ///
    /// # Errors
    ///
    /// As [`AssetSource::fetch`], for the decode steps before the cut.
    pub fn read_head_prefix(&self, id: AssetId, len: usize) -> Result<Vec<u8>, StoreError> {
        let Ok(file_id) = u32::try_from(id.raw()) else {
            return Err(StoreError::NotFound { origin: NAME, id });
        };
        let raw = self
            .archive
            .lock()
            .map_err(|_| StoreError::Unavailable { origin: NAME })?
            .read_head_raw(file_id);
        raw.and_then(|raw| raw.plain_prefix(file_id, len))
            .map_err(|error| match error {
                LegacyError::FileNotFound(_) => StoreError::NotFound { origin: NAME, id },
                other => legacy_err(other),
            })
    }

    /// Reads stream `stream` of `id`'s chain as plaintext
    /// ([`AssetSource::fetch_stream`]): the lock covers the read and its CRC,
    /// the decode runs after it, as [`Self::read`]. A chain without that
    /// stream, or an id no record names, is `NotFound`.
    fn read_stream(&self, id: AssetId, stream: u16) -> Result<Asset, StoreError> {
        let Ok(file_id) = u32::try_from(id.raw()) else {
            return Err(StoreError::NotFound { origin: NAME, id });
        };
        let raw = self
            .archive
            .lock()
            .map_err(|_| StoreError::Unavailable { origin: NAME })?
            .read_raw(eden_core::SourceKey::Archive { file_id, stream });
        let bytes = raw
            .and_then(|raw| raw.into_plain(file_id))
            .map_err(|error| match error {
                LegacyError::FileNotFound(_) | LegacyError::StreamNotFound { .. } => {
                    StoreError::NotFound { origin: NAME, id }
                }
                other => legacy_err(other),
            })?;
        Ok(Asset {
            id,
            bytes: bytes.into(),
            provenance: Provenance::LegacyArchive,
            verification: Verification::Independent,
        })
    }

    /// Reads one asset's head-stream plaintext.
    fn read(&self, id: AssetId) -> Result<Asset, StoreError> {
        let Ok(file_id) = u32::try_from(id.raw()) else {
            // Wider than a legacy file id, so no directory record can name it.
            // `NotFound` rather than a malformed-input error: a composing
            // source must be able to fall through to a source with a wider id
            // space, which is what `error.rs` reserves this variant for.
            return Err(StoreError::NotFound { origin: NAME, id });
        };
        // A poisoned lock means a previous reader panicked mid-read. The
        // archive itself is untouched -- reads never mutate it beyond the
        // reader's seek position, which the next read sets -- but the panic is
        // Eden being broken rather than the asset being absent, so this must
        // NOT fall through to another source. `Unavailable` is the variant
        // whose `should_fall_through` is already `false` for that reason.
        //
        // The lock covers the seek-and-read alone; the guard is a temporary
        // and drops at the end of this statement, so the CRC'd extent decodes
        // after it (`read_plain` under the lock serialised every
        // decompression behind it). Same bytes: `read_plain` is these two
        // halves.
        let raw = self
            .archive
            .lock()
            .map_err(|_| StoreError::Unavailable { origin: NAME })?
            .read_head_raw(file_id);
        let bytes = raw
            .and_then(|raw| raw.into_plain(file_id))
            .map_err(|error| match error {
                LegacyError::FileNotFound(_) => StoreError::NotFound { origin: NAME, id },
                other => legacy_err(other),
            })?;
        Ok(Asset {
            id,
            bytes: bytes.into(),
            provenance: Provenance::LegacyArchive,
            verification: Verification::Independent,
        })
    }
}

impl AssetSource for LegacyArchiveSource {
    fn name(&self) -> &'static str {
        NAME
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        // Synchronous work behind an async signature, as `source.rs` "Why
        // async here at all" permits: async is a completion-notification
        // mechanism, and this completes immediately on the calling thread.
        ready(self.read(req.id))
    }

    fn fetch_stream(&self, id: AssetId, stream: u16) -> BoxFuture<'_, Result<Asset, StoreError>> {
        ready(self.read_stream(id, stream))
    }

    fn probe(&self, id: AssetId) -> Presence {
        // A binary search over an in-memory Vec: no IO, which is what the
        // trait requires. Still non-authoritative -- the directory may name a
        // record whose extent fails its CRC on read.
        let present =
            u32::try_from(id.raw()).is_ok_and(|file_id| self.ids.binary_search(&file_id).is_ok());
        if present {
            Presence::Present
        } else {
            Presence::Absent
        }
    }

    fn fetch_many(&self, ids: Vec<AssetId>, out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            for id in ids {
                let req = FetchRequest::one_off(id);
                let result = self.fetch(req).await;
                if out
                    .send(Completion {
                        id,
                        request: req.request,
                        result,
                    })
                    .is_err()
                {
                    // The receiver dropped: the batch's cancellation signal.
                    // Nothing to unwind on a read path.
                    return;
                }
            }
        })
    }
}

/// Wraps a legacy-reader failure, naming this source as the origin.
fn legacy_err(error: LegacyError) -> StoreError {
    StoreError::Legacy {
        origin: NAME,
        error,
    }
}
