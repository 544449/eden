//! The network↔storage join: fetch from upstream, persist, then return.
//!
//! Eden-original; no reference-project provenance.
//!
//! This is the crate's reason to exist. The crate graph forbids
//! `eden-network → eden-container` because *"transport must not decide what is
//! worth storing"*, and interposes `eden-store` at L3 as the only crate
//! depending on both. **This type is that edge.**
//!
//! # The five steps, and which of them are here
//!
//! The download-to-container path is split across three layers:
//!
//! 1. `eden-network` validates the attacker-controlled `output_bytes` **before
//!    any buffer exists**. No layer above may be the *first* to check it, and
//!    no layer above may re-derive an allocation size from a wire field.
//! 2. `eden-network` decodes and CRC-checks on receipt. A mismatch drops the
//!    buffer and re-requests inside the session; it never reaches here.
//! 3. `eden-network` hands **plain bytes** up: `eden-store` never
//!    holds a compressed blob and gets no `eden-compress` edge — and it has
//!    none, which the crate-boundary check enforces from the manifest.
//! 4. **`eden-store` decides whether the bytes are worth keeping**, and
//!    performs the provisioning-level integrity check: *is this the asset that
//!    was asked for*. That is [`WriteThroughSource`], below.
//! 5. `eden-container` transcodes and writes. **Choosing the codec is the
//!    container's decision and nobody else's**, which is why nothing here
//!    names LZ4.
//!
//! # What step 4 is, precisely
//!
//! The identity check — `upstream returned asset X for a request for asset Y`
//! — is [`crate::error::StoreError::WrongAsset`], and it does **not** fall
//! through to another source: a source serving the wrong asset is a fault to
//! surface, not one to download over.
//!
//! Step 4 also has a *content digest* comparison against what
//! the container already holds, for idempotent re-import. That half is **not
//! implemented here**, because it needs an accessor the container does not yet
//! expose — the XXH3-128 lives in the record header, and `Container` publishes
//! location and length, not the digest. It is not approximated: re-comparing by
//! re-reading and re-hashing would be a *different* check wearing the same
//! name, and the container format exists to stop exactly that.
//!
//! # Category preservation
//!
//! Restated because it is easy to break here: a
//! checksum failure on downloaded bytes must **not** be wrapped into a
//! transport error because the download is "where it came from". The bytes
//! arrived intact as a transport event and failed verification as an integrity
//! event. Those are different facts with different remedies, and this type
//! passes each through unchanged.

use crate::asset::{Asset, Completion, FetchRequest, Presence};
use crate::error::StoreError;
use crate::source::{AssetSource, AssetStore, BoxFuture, fetch_all_concurrently};
use eden_core::AssetId;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};

/// Time spent committing — the container write with its `fsync`s. A
/// measurement only; nothing reads it to decide anything.
///
/// Two writers of it: `LocalContainerStore`'s commit thread adds its busy time
/// (the `-image` chain, shared with the file-service driver for its split),
/// and [`WriteThroughSource`] adds how long it waited on [`AssetStore::put`]
/// (its own clock unless given one; with a queued store that wait includes
/// the queue). Cloning shares the total.
#[derive(Clone, Debug, Default)]
pub struct CommitClock(Arc<AtomicU64>);

impl CommitClock {
    /// Adds one commit's duration.
    pub fn add(&self, spent: Duration) {
        self.0.fetch_add(
            u64::try_from(spent.as_nanos()).unwrap_or(u64::MAX),
            Ordering::Relaxed,
        );
    }

    /// The total so far.
    #[must_use]
    pub fn total(&self) -> Duration {
        Duration::from_nanos(self.0.load(Ordering::Relaxed))
    }
}

/// What a write-through stores for a served file. The
/// format decision is the caller's (`eden-client`, the client's download
/// bloat); this crate passes bytes and never looks inside them.
pub trait StoredFormOf: Send + Sync + std::fmt::Debug {
    /// The bytes to store for `id`, served as `served`: `Ok(None)` stores
    /// them as served, `Ok(Some(b))` stores (and serves) `b` instead, and
    /// `Err(reason)` discards the file ([`StoreError::Discarded`]).
    /// `upstream` serves the other files the decision reads.
    ///
    /// # Errors
    ///
    /// Why the stored form could not be made.
    fn stored(
        &self,
        id: AssetId,
        served: &[u8],
        upstream: &dyn AssetSource,
    ) -> Result<Option<Vec<u8>>, String>;

    /// Whether [`Self::stored`] for `served` is quick and reads nothing (it
    /// then runs where the fetch is polled; else on the write-through's own
    /// workers, off the fetches polled beside it). A slow one must not wait
    /// on another slow one: the workers are few.
    fn is_quick(&self, served: &[u8]) -> bool {
        let _ = served;
        false
    }
}

/// Fetches from `upstream` and persists into `store` before returning.
///
/// **Not a cache**, and the name is load-bearing: this is the
/// authoritative write path, its failures are worth surfacing, and its
/// contents are never evicted. Calling it a cache invites the next contributor
/// to make it lossy, at which point a successfully downloaded asset can
/// silently vanish.
#[derive(Debug)]
pub struct WriteThroughSource {
    upstream: Arc<dyn AssetSource>,
    store: Arc<dyn AssetStore>,
    commit: CommitClock,
    form: Option<Arc<dyn StoredFormOf>>,
    /// The workers [`StoredFormOf::stored`] runs on, started with the first
    /// served file: a map's stored form reads its models (each a fetch), and
    /// run inline it held up every fetch polled with it.
    forms: std::sync::OnceLock<crate::pool::IoPool>,
}

/// [`WriteThroughSource`]'s stored-form workers and their queue.
const FORM_THREADS: usize = 4;
const FORM_QUEUE: usize = 64;

impl WriteThroughSource {
    /// Joins a source to a store.
    #[must_use]
    pub fn new(upstream: Arc<dyn AssetSource>, store: Arc<dyn AssetStore>) -> Self {
        Self::with_commit_clock(upstream, store, CommitClock::default())
    }

    /// As [`Self::new`], timing every commit into `commit`.
    #[must_use]
    pub fn with_commit_clock(
        upstream: Arc<dyn AssetSource>,
        store: Arc<dyn AssetStore>,
        commit: CommitClock,
    ) -> Self {
        Self {
            upstream,
            store,
            commit,
            form: None,
            forms: std::sync::OnceLock::new(),
        }
    }

    /// Stores what `form` makes of each served file.
    #[must_use]
    pub fn with_stored_form(mut self, form: Option<Arc<dyn StoredFormOf>>) -> Self {
        self.form = form;
        self
    }

    /// Time spent in the store's `put` so far. See [`CommitClock`].
    #[must_use]
    pub fn commit_time(&self) -> Duration {
        self.commit.total()
    }
}

impl AssetSource for WriteThroughSource {
    fn name(&self) -> &'static str {
        "write-through"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        Box::pin(async move {
            let mut asset = self.upstream.fetch(req).await?;

            // Step 4's identity half. Cheap, and it catches the failure mode a
            // checksum cannot see: intact bytes for the wrong asset.
            if asset.id != req.id {
                return Err(StoreError::WrongAsset {
                    expected: req.id,
                    found: asset.id,
                    origin: self.upstream.name(),
                });
            }

            // The stored form, made once here at the write
            // (the client's download bloat); readers read what is stored.
            let made = match &self.form {
                None => Ok(None),
                Some(form) if form.is_quick(&asset.bytes) => {
                    form.stored(asset.id, &asset.bytes, self.upstream.as_ref())
                }
                Some(form) => {
                    let (form, upstream, id, served) = (
                        Arc::clone(form),
                        Arc::clone(&self.upstream),
                        asset.id,
                        Arc::clone(&asset.bytes),
                    );
                    let pool = self.forms.get_or_init(|| {
                        crate::pool::IoPool::new("stored-form", FORM_THREADS, FORM_QUEUE)
                    });
                    match pool.submit(move || form.stored(id, &served, upstream.as_ref())) {
                        Ok(done) => done
                            .await
                            .unwrap_or_else(|_| Err("its stored-form worker was lost".to_owned())),
                        Err(_) => Err("the stored-form workers are shut down".to_owned()),
                    }
                }
            };
            match made {
                Ok(None) => {}
                Ok(Some(bytes)) => asset.bytes = Arc::from(bytes.into_boxed_slice()),
                Err(reason) => {
                    return Err(StoreError::Discarded {
                        id: asset.id,
                        origin: self.upstream.name(),
                        reason,
                    });
                }
            }

            // Persisting is the authoritative write, so its failure is the
            // caller's failure. Returning the bytes anyway and logging a
            // warning would make "the download succeeded" mean two different
            // things depending on the disk.
            let started = Instant::now();
            let put = self.store.put(asset.id, Arc::clone(&asset.bytes)).await;
            self.commit.add(started.elapsed());
            put?;

            // The asset is returned with the provenance it *arrived* with, not
            // rewritten to LocalContainer. It came from the network in this
            // process; a later read is what comes from the container, and
            // conflating the two is how a cache-poisoning diagnosis loses the
            // one fact it needs.
            Ok(asset)
        })
    }

    fn probe(&self, id: AssetId) -> Presence {
        // Deferred to upstream, and never to the store: `probe` answers "will
        // `fetch` avoid the network", and this type's `fetch` always consults
        // upstream. Answering `Present` from the store would be a lie about
        // what this source does.
        self.upstream.probe(id)
    }

    /// Every id at once, through `source::fetch_all_concurrently`.
    ///
    /// # What concurrency does to the write arm, stated because it is the
    /// half a reader would not check
    ///
    /// Each fetch here is *upstream, then `put`*. Serialised, the puts happen
    /// in submission order; concurrent, they do not — so the question is
    /// whether anything depended on that order. Three answers, and none of
    /// them is a new hazard:
    ///
    /// - **The puts are still serialised, one level down.**
    ///   `LocalContainerStore::put` hands them to one commit thread, so two
    ///   commits never interleave. The three `fsync`s whose ordering is
    ///   frozen are inside one commit and are untouched.
    /// - **Between distinct ids there is no order to lose.** No record's
    ///   durability depends on another's, and a `put` answers only after the
    ///   commit that holds it.
    /// - **A duplicated id in one batch is the one case that changes**, from
    ///   *last submitted wins* to *last committed wins*. Both write the same
    ///   bytes unless upstream answered one id two ways, which is a fault the
    ///   identity check above cannot see either. `with_prefetch` deduplicates
    ///   before it calls this; the trait does not require callers to.
    fn fetch_many(&self, ids: Vec<AssetId>, out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        fetch_all_concurrently(self, ids, out)
    }
}

/// An ordered fallback chain.
///
/// The fallthrough policy, with the two rows that must **not** fall
/// through preserved in [`StoreError::should_fall_through`]:
///
/// - A **storage** failure fails the chain. A failing or full disk is not
///   fixed by a download, and `DiskFull` needs to reach the user with its
///   numbers intact.
/// - A **wrong asset** fails the chain, for the reason above.
///
/// When every source fails it returns the **first non-`NotFound` error**: the
/// first is the one nearest the local disk and therefore the most actionable,
/// and replacing the list with a summary of the last loses the distinction the
/// user needs.
#[derive(Debug)]
pub struct CompositeSource {
    sources: Vec<Arc<dyn AssetSource>>,
}

impl CompositeSource {
    /// Builds a chain, tried in order.
    #[must_use]
    pub fn new(sources: Vec<Arc<dyn AssetSource>>) -> Self {
        Self { sources }
    }
}

impl AssetSource for CompositeSource {
    fn name(&self) -> &'static str {
        "composite"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        Box::pin(async move {
            let mut first_real_error: Option<StoreError> = None;
            let mut last_not_found: Option<StoreError> = None;

            for source in &self.sources {
                match source.fetch(req).await {
                    Ok(asset) => return Ok(asset),
                    Err(e) if e.should_fall_through() => {
                        if matches!(e, StoreError::NotFound { .. }) {
                            last_not_found = Some(e);
                        } else if first_real_error.is_none() {
                            first_real_error = Some(e);
                        }
                    }
                    Err(e) => return Err(e),
                }
            }

            Err(first_real_error
                .or(last_not_found)
                .unwrap_or(StoreError::NotFound {
                    id: req.id,
                    origin: "composite",
                }))
        })
    }

    /// The first source that keeps the stream, by the same fall-through as
    /// [`Self::fetch`].
    fn fetch_stream(&self, id: AssetId, stream: u16) -> BoxFuture<'_, Result<Asset, StoreError>> {
        Box::pin(async move {
            let mut first_real_error: Option<StoreError> = None;
            for source in &self.sources {
                match source.fetch_stream(id, stream).await {
                    Ok(asset) => return Ok(asset),
                    Err(e) if e.should_fall_through() => {
                        if !matches!(e, StoreError::NotFound { .. }) && first_real_error.is_none() {
                            first_real_error = Some(e);
                        }
                    }
                    Err(e) => return Err(e),
                }
            }
            Err(first_real_error.unwrap_or(StoreError::NotFound {
                id,
                origin: "composite",
            }))
        })
    }

    fn probe(&self, id: AssetId) -> Presence {
        let mut any_unknown = false;
        for source in &self.sources {
            match source.probe(id) {
                Presence::Present => return Presence::Present,
                Presence::Unknown => any_unknown = true,
                Presence::Absent => {}
            }
        }
        if any_unknown {
            // "Cannot say, so you must actually try" -- the distinction a
            // boolean would destroy.
            Presence::Unknown
        } else {
            Presence::Absent
        }
    }

    /// Every id at once, through `source::fetch_all_concurrently`.
    ///
    /// **This is the layer where a batch was being taken apart.** A serial
    /// loop here made every source below it serial too, however well they
    /// pipeline: `NetworkSource::fetch_many` never saw the batch, because a
    /// composite walks its chain per id. Each id now runs its own walk —
    /// container first, network behind it — and the misses reach the file
    /// service together instead of one at a time.
    ///
    /// The fallthrough policy is per id and is unchanged: concurrency reorders
    /// nothing within one id's chain, and no id's outcome has ever depended on
    /// another's.
    fn fetch_many(&self, ids: Vec<AssetId>, out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        fetch_all_concurrently(self, ids, out)
    }
}

#[cfg(test)]
mod tests;
