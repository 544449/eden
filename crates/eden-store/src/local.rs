//! Eden's own container, behind [`AssetSource`] and [`AssetStore`].
//!
//! Reads dispatch to the bounded IO-and-decode pool and await a oneshot; the
//! decode is CPU-bound work over `&[u8]` and running it on an async executor
//! would stall every network task sharing that worker.
//!
//! Writes go to the store's own **commit thread**: one worker behind a queue
//! of [`COMMIT_QUEUE_DEPTH`]. One worker, so commits happen in submission
//! order; the caller's thread only hands the bytes over. Inline, ~18 ms of
//! commit per asset ran on the fetch thread, serial with the network. The puts
//! waiting when the worker reaches one share ONE commit (the container's three
//! ordered `fsync`s and one index merge): a commit costs ~5 ms plus a copy of
//! the whole index (~8 ms more at 170k assets), so one commit per asset capped
//! a download near the commit rate.
//!
//! # What the container has already checked, and what it has not
//!
//! `Container::read` verifies **two** of the three integrity checks before
//! these types see a byte: the XXH3-64 over the stored bytes, and the XXH3-128
//! content digest over the decompressed payload. That is why a successful read
//! here is [`Verification::Independent`] — the values came from a record header
//! Eden wrote and checksummed itself, not from whoever supplied the bytes.
//!
//! It is **not** the wire CRC, and it is **not** authenticity.
//! No layer may cite another's check as discharging its
//! own, and none of the three is a trust boundary against a hostile service.
//!
//! [`Verification::Independent`]: crate::asset::Verification::Independent

use crate::asset::{Asset, Completion, FetchRequest, Presence, Provenance, Verification};
use crate::error::StoreError;
use crate::pool::IoPool;
use crate::source::{AssetSource, AssetStore, BoxFuture, ready};
use crate::write_through::CommitClock;
use eden_container::format::index::IndexEntry;
use eden_container::format::superblock::OpKind;
use eden_container::{Container, ContainerError, ContainerWriter};
use eden_core::AssetId;
use std::collections::HashMap;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

/// Commit threads. **One**, and that is the ordering guarantee: a single
/// worker draining a FIFO commits in submission order, exactly as the inline
/// write did. There is one writer, so a second thread would only wait on it.
pub const COMMIT_WRITERS: usize = 1;

/// Puts queued for the commit thread before `put` blocks its caller.
///
/// Eden's number: `-image` keeps 16 fetches in flight (`REQUEST_WINDOW`), so
/// 16 queued commits never stall it on a healthy disk, and the bound is what
/// a slow disk throttles the download with. Each entry holds one asset's
/// bytes, which the fetch already holds.
pub const COMMIT_QUEUE_DEPTH: usize = 16;

const NAME: &str = "local-container";

/// Reads Eden's own on-disk container.
#[derive(Debug)]
pub struct LocalContainerSource {
    container: Arc<Container>,
    pool: Arc<IoPool>,
    /// The damaged records ([`Self::distrust`]): each id and where its record lay.
    distrusted: OnceLock<HashMap<AssetId, IndexEntry>>,
}

impl LocalContainerSource {
    /// Wraps an open container and the pool its reads run on.
    ///
    /// The pool is passed in rather than created here: the design wants **one**
    /// dedicated pool, shared, so that a burst of zone-load decodes is bounded
    /// as a whole rather than per source.
    #[must_use]
    pub const fn new(container: Arc<Container>, pool: Arc<IoPool>) -> Self {
        Self {
            container,
            pool,
            distrusted: OnceLock::new(),
        }
    }

    /// Answers `ids`, whose records are damaged, as not held until another record is
    /// committed over each, so a chain fetches them again. The damaged records stay where
    /// they are. Only the first call counts.
    pub fn distrust(&self, ids: &[AssetId]) {
        let _first = self.distrusted.set(
            ids.iter()
                .filter_map(|&id| Some((id, self.container.index_entry(id)?)))
                .collect(),
        );
    }

    /// Whether `id`'s record is still the one [`Self::distrust`] was told of.
    fn is_distrusted(&self, id: AssetId) -> bool {
        self.distrusted
            .get()
            .and_then(|records| records.get(&id))
            .is_some_and(|old| self.container.index_entry(id).as_ref() == Some(old))
    }

    /// The container behind this source.
    #[must_use]
    pub fn container(&self) -> &Arc<Container> {
        &self.container
    }

    /// Submits one read to the pool.
    ///
    /// The submit happens **here**, on the calling thread, not inside the
    /// returned future: [`IoPool::submit`] blocks when the queue is full, and
    /// blocking inside a future would occupy an executor worker. See
    /// `pool`'s module docs.
    fn submit_read(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        let (id, request) = (req.id, req.request.0);
        if self.is_distrusted(id) {
            return ready(Err(StoreError::NotFound { id, origin: NAME }));
        }
        let container = Arc::clone(&self.container);
        let submitted = self.pool.submit(move || {
            let generation = container.generation();
            container.read(id).map(|bytes| Asset {
                id,
                bytes: Arc::from(bytes.into_boxed_slice()),
                provenance: Provenance::LocalContainer {
                    generation,
                    read_as: None,
                },
                verification: Verification::Independent,
            })
        });

        match submitted {
            Ok(completion) => Box::pin(answered(id, request, completion)),
            Err(_) => ready(Err(StoreError::PoolShutDown)),
        }
    }
}

/// The pool's answer to the read of `id`. A read whose job panicked is
/// [`StoreError::PoolLost`], naming `request`.
async fn answered(
    id: AssetId,
    request: u64,
    completion: crate::pool::Completion<Result<Asset, ContainerError>>,
) -> Result<Asset, StoreError> {
    match completion.await {
        Ok(Ok(asset)) => Ok(asset),
        Ok(Err(error)) => Err(classify(id, error)),
        Err(_) => Err(StoreError::PoolLost { id, request }),
    }
}

/// Maps a container failure onto the provisioning vocabulary.
///
/// `NotFound` is lifted out of `ContainerError` deliberately: it is the one
/// container outcome that is **normal** in a fallthrough chain — "not here,
/// try the next" — while every other one means the disk or the data is wrong
/// and must not be papered over by a download.
fn classify(id: AssetId, error: ContainerError) -> StoreError {
    match error {
        ContainerError::NotFound(_) => StoreError::NotFound { id, origin: NAME },
        other => StoreError::Container {
            origin: NAME,
            error: other,
        },
    }
}

impl AssetSource for LocalContainerSource {
    fn name(&self) -> &'static str {
        NAME
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        self.submit_read(req)
    }

    fn probe(&self, id: AssetId) -> Presence {
        // An in-memory binary search over the index snapshot: no IO, which is
        // what the trait's "must not block for more than microseconds"
        // requires. It is still non-authoritative -- the entry may name a
        // record whose checksum fails on read.
        if self.container.contains(id) && !self.is_distrusted(id) {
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
                    // The receiver dropped, which is the batch's cancellation
                    // signal. Nothing to unwind: no
                    // commit is in flight on a read path.
                    return;
                }
            }
        })
    }
}

/// Writes into Eden's own on-disk container.
///
/// Holds the writer for its whole life, which is what makes the design's *"exactly
/// one writer, enforced by type"* reach across `put` calls: a second
/// `LocalContainerStore` over the same container cannot be constructed,
/// because `Container::open_writer` refuses.
#[derive(Debug)]
pub struct LocalContainerStore {
    /// `None` once [`Self::close`] has run: the writer is consumed by its own
    /// `close`, and a `put` after that is refused rather than reopened.
    writer: Arc<Mutex<Option<ContainerWriter>>>,
    pool: Arc<IoPool>,
    /// The commit thread; `None` once [`Self::close`] has drained it.
    committer: Mutex<Option<IoPool>>,
    /// The commit thread's busy time.
    commit: CommitClock,
    /// Puts handed over and not yet committed ([`commit_waiting`]).
    waiting: Arc<Waiting>,
}

/// Where a waiting put's answer goes.
type Answer = Arc<Mutex<Option<Result<(), StoreError>>>>;

/// The puts the commit thread has not reached, in submission order.
type Waiting = Mutex<Vec<(AssetId, Arc<[u8]>, Answer)>>;

impl LocalContainerStore {
    /// Takes the container's writer.
    ///
    /// # Errors
    ///
    /// [`StoreError::Container`] wrapping `WriterLocked` if a writer is
    /// already outstanding.
    pub fn new(container: &Arc<Container>, pool: Arc<IoPool>) -> Result<Self, StoreError> {
        Self::with_commit_clock(container, pool, CommitClock::default())
    }

    /// As [`Self::new`], timing each commit into `commit` (the throughput
    /// split's `commit`).
    ///
    /// # Errors
    ///
    /// As [`Self::new`].
    pub fn with_commit_clock(
        container: &Arc<Container>,
        pool: Arc<IoPool>,
        commit: CommitClock,
    ) -> Result<Self, StoreError> {
        let writer = container
            .open_writer()
            .map_err(|error| StoreError::Container {
                origin: NAME,
                error,
            })?;
        Ok(Self {
            writer: Arc::new(Mutex::new(Some(writer))),
            pool,
            committer: Mutex::new(Some(IoPool::new(
                "eden-commit",
                COMMIT_WRITERS,
                COMMIT_QUEUE_DEPTH,
            ))),
            commit,
            waiting: Arc::default(),
        })
    }

    /// The clock the commit thread adds to.
    #[must_use]
    pub fn commit_clock(&self) -> CommitClock {
        self.commit.clone()
    }

    /// Hands `job` to the commit thread and returns its answer as a future.
    ///
    /// **Blocks while the queue is full** — on the calling thread, before the
    /// future exists (`pool`'s module docs) — which is the bound.
    fn submit<F>(&self, job: F) -> BoxFuture<'_, Result<(), StoreError>>
    where
        F: FnOnce(&Mutex<Option<ContainerWriter>>) -> Result<(), StoreError> + Send + 'static,
    {
        let writer = Arc::clone(&self.writer);
        let clock = self.commit.clone();
        let submitted = lock(&self.committer).as_ref().map(|committer| {
            committer.submit(move || {
                let started = Instant::now();
                let result = job(&writer);
                clock.add(started.elapsed());
                result
            })
        });
        match submitted {
            Some(Ok(done)) => Box::pin(async move {
                // `Lost` is a commit thread that died mid-job: nothing was
                // answered, so nothing is claimed to be kept.
                done.await
                    .unwrap_or(Err(StoreError::Unavailable { origin: NAME }))
            }),
            // Closed: the committer is gone, as the writer is.
            Some(Err(_)) | None => ready(Err(StoreError::Unavailable { origin: NAME })),
        }
    }

    /// Publishes a fresh index snapshot and drops the delta log.
    ///
    /// # Errors
    ///
    /// [`StoreError::Container`] if the snapshot cannot be written;
    /// [`StoreError::Unavailable`] after [`Self::close`].
    pub fn checkpoint(&self) -> Result<(), StoreError> {
        with_writer(&self.writer, ContainerWriter::checkpoint)
    }

    /// Records a graceful close through `ContainerWriter::close`, so the next
    /// open does not report the run as unclean.
    ///
    /// **Dropping the writer is not a close.** Every commit writes
    /// `clean_shutdown = false`, and only `close` writes `true`, so a writer
    /// that is merely dropped leaves every later open warning that the previous
    /// run did not close cleanly, and that warning is the only crash signal the
    /// container has. No data depends on it: recovery runs off the high-water
    /// mark and the delta log.
    ///
    /// Idempotent: a second call finds no writer and does nothing. Every
    /// `put` after it is refused with [`StoreError::Unavailable`]: a fetch
    /// still in flight when the chain closes is not kept, and that asset is
    /// simply fetched again by the next run.
    ///
    /// # Errors
    ///
    /// [`StoreError::Container`] if the closing superblock cannot be written.
    pub fn close(&self) -> Result<(), StoreError> {
        // The commit thread first: `shutdown` drains what is queued, so every
        // put handed over before the close is committed, not refused.
        let committer = lock(&self.committer).take();
        if let Some(committer) = committer {
            committer.shutdown();
        }
        let writer = lock(&self.writer).take();
        match writer {
            Some(writer) => writer.close().map_err(|error| StoreError::Container {
                origin: NAME,
                error,
            }),
            None => Ok(()),
        }
    }
}

/// Locks, recovering from a poisoned mutex: the guarded values are a writer
/// handle and a pool, and a panic elsewhere breaks neither.
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A put's job on the commit thread: answered already when an earlier job
/// took it into its commit; else every waiting put is written and committed
/// once, each answered (the first failure carries the cause, the rest of a
/// failed commit read `Unavailable`: not kept).
fn commit_waiting(
    writer: &Mutex<Option<ContainerWriter>>,
    waiting: &Waiting,
    own: &Answer,
) -> Result<(), StoreError> {
    if let Some(answer) = lock(own).take() {
        return answer;
    }
    let group = std::mem::take(&mut *lock(waiting));
    let mut kept = Vec::with_capacity(group.len());
    // `None`: committed; `Some(None)`: the writer is closed.
    let mut guard = lock(writer);
    let failed = if let Some(w) = guard.as_mut() {
        for (id, bytes, answer) in group {
            match w.put(id, &bytes) {
                Ok(()) => kept.push(answer),
                Err(error) => *lock(&answer) = Some(Err(container_error(error))),
            }
        }
        w.commit(OpKind::Stream).err().map(Some)
    } else {
        kept.extend(group.into_iter().map(|(_, _, answer)| answer));
        Some(None)
    };
    drop(guard);
    let committed = failed.is_none();
    let mut first = failed.flatten().map(container_error);
    for answer in kept {
        *lock(&answer) = Some(if committed {
            Ok(())
        } else {
            Err(first
                .take()
                .unwrap_or(StoreError::Unavailable { origin: NAME }))
        });
    }
    lock(own)
        .take()
        .unwrap_or(Err(StoreError::Unavailable { origin: NAME }))
}

/// The container's failure as this store's.
const fn container_error(error: ContainerError) -> StoreError {
    StoreError::Container {
        origin: NAME,
        error,
    }
}

fn with_writer<F>(writer: &Mutex<Option<ContainerWriter>>, f: F) -> Result<(), StoreError>
where
    F: FnOnce(&mut ContainerWriter) -> Result<(), ContainerError>,
{
    let mut guard = lock(writer);
    // Closed: the writer is gone, so nothing can be written. `Unavailable`
    // is the variant for a component that has stopped, and it does not
    // fall through.
    let writer = guard
        .as_mut()
        .ok_or(StoreError::Unavailable { origin: NAME })?;
    f(writer).map_err(|error| StoreError::Container {
        origin: NAME,
        error,
    })
}

impl AssetStore for LocalContainerStore {
    fn name(&self) -> &'static str {
        NAME
    }

    fn put(&self, id: AssetId, bytes: Arc<[u8]>) -> BoxFuture<'_, Result<(), StoreError>> {
        // On the commit thread, not inline: inline, the fetch thread waited
        // for the disk and the download stood still. The commit thread takes
        // every put waiting when it gets there into ONE commit (three
        // `fsync`s and one index merge for all of them), and answers each
        // only after that commit: a put is still durable before it is Ok.
        let answer = Answer::default();
        lock(&self.waiting).push((id, bytes, Arc::clone(&answer)));
        let waiting = Arc::clone(&self.waiting);
        self.submit(move |writer| commit_waiting(writer, &waiting, &answer))
    }
}

/// The pool a store was built with, so a composition root can confirm the
/// source and the store share one.
impl LocalContainerStore {
    /// The bounded pool this store was given.
    #[must_use]
    pub fn pool(&self) -> &Arc<IoPool> {
        &self.pool
    }
}

#[cfg(test)]
mod tests {
    use super::{
        COMMIT_QUEUE_DEPTH, COMMIT_WRITERS, LocalContainerSource, LocalContainerStore, answered,
        lock,
    };
    use crate::asset::{Asset, FetchRequest, RequestId};
    use crate::error::StoreError;
    use crate::pool::{IoPool, block_on};
    use crate::source::{AssetSource, AssetStore};
    use eden_container::{Container, ContainerError, ContainerOptions};
    use eden_core::AssetId;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            static N: AtomicUsize = AtomicUsize::new(0);
            let mut p = std::env::temp_dir();
            p.push(format!(
                "eden-store-local-{label}-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).expect("create temp dir");
            Self(p)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn store(dir: &TempDir) -> LocalContainerStore {
        Container::create(dir.path(), ContainerOptions::default()).expect("create");
        let container = Container::open(dir.path()).expect("open");
        LocalContainerStore::new(&container, Arc::new(IoPool::new("test", 1, 4))).expect("writer")
    }

    fn bytes(text: &str) -> Arc<[u8]> {
        Arc::from(text.as_bytes().to_vec().into_boxed_slice())
    }

    /// Fails with more than one commit thread, where two puts of one id can
    /// land in either order: one worker, FIFO, and the later put of an id is
    /// the one the container keeps.
    #[test]
    fn commits_land_in_submission_order_on_one_thread() {
        let dir = TempDir::new("order");
        let store = store(&dir);
        assert_eq!(
            lock(&store.committer).as_ref().map(IoPool::worker_count),
            Some(COMMIT_WRITERS)
        );
        assert_eq!(
            COMMIT_WRITERS, 1,
            "one writer thread is the ordering guarantee"
        );

        let id = AssetId::from_raw(7);
        let (first, second) = {
            // Both queued behind a held writer, so neither can overtake.
            let _held = lock(&store.writer);
            (
                store.put(id, bytes("first")),
                store.put(id, bytes("second")),
            )
        };
        block_on(first).expect("first committed");
        block_on(second).expect("second committed");
        store.close().expect("close");

        let reopened = Container::open(dir.path()).expect("reopen");
        assert_eq!(reopened.read(id).expect("held"), b"second");
    }

    /// Puts waiting behind a busy commit thread share one commit, not one each
    /// with its three `fsync`s and a copy of the whole index; each is answered
    /// only after it, every one kept.
    #[test]
    fn waiting_puts_share_one_commit() {
        let dir = TempDir::new("group");
        Container::create(dir.path(), ContainerOptions::default()).expect("create");
        let container = Container::open(dir.path()).expect("open");
        let store = LocalContainerStore::new(&container, Arc::new(IoPool::new("test", 1, 4)))
            .expect("writer");
        let before = container.generation();
        let puts: Vec<_> = {
            let _held = lock(&store.writer);
            (1..=8)
                .map(|n| store.put(AssetId::from_raw(n), bytes("x")))
                .collect()
        };
        for put in puts {
            block_on(put).expect("committed");
        }
        let commits = container.generation() - before;
        assert!(commits <= 2, "{commits} commits for 8 waiting puts");
        store.close().expect("close");
        let reopened = Container::open(dir.path()).expect("reopen");
        for n in 1..=8 {
            assert_eq!(reopened.read(AssetId::from_raw(n)).expect("kept"), b"x");
        }
    }

    /// The commit thread's error is not swallowed: a writer gone under a queued
    /// put answers that put `Unavailable`, and so does a put after `close`, which a
    /// second time does nothing.
    #[test]
    fn a_failing_put_surfaces_through_its_future() {
        let dir = TempDir::new("fail");
        let store = store(&dir);
        let taken = lock(&store.writer).take();
        let error = block_on(store.put(AssetId::from_raw(1), bytes("x")))
            .expect_err("no writer to commit with");
        assert!(matches!(error, StoreError::Unavailable { .. }), "{error:?}");

        *lock(&store.writer) = taken;
        store.close().expect("close");
        store.close().expect("a second close does nothing");
        let error = block_on(store.put(AssetId::from_raw(2), bytes("y"))).expect_err("closed");
        assert!(matches!(error, StoreError::Unavailable { .. }), "{error:?}");
        assert!(!error.should_fall_through());
    }

    /// The hand-over is bounded, so a slow disk cannot let every fetched asset
    /// pile up in memory: with the writer held, one put is on the commit
    /// thread, `COMMIT_QUEUE_DEPTH` wait, and the next caller blocks until the
    /// disk frees a slot.
    #[test]
    fn the_commit_queue_is_bounded_and_backpressures_the_caller() {
        let dir = TempDir::new("bounded");
        let store = store(&dir);
        let returned = AtomicUsize::new(0);
        let total = COMMIT_QUEUE_DEPTH.saturating_add(5);

        std::thread::scope(|scope| {
            let held = lock(&store.writer);
            let caller = scope.spawn(|| {
                (0..total)
                    .map(|i| {
                        let raw = u64::try_from(i).expect("small");
                        let done = store.put(AssetId::from_raw(raw), bytes("z"));
                        returned.fetch_add(1, Ordering::Relaxed);
                        done
                    })
                    .collect::<Vec<_>>()
            });
            let blocked = COMMIT_QUEUE_DEPTH.saturating_add(1);
            let began = std::time::Instant::now();
            while returned.load(Ordering::Relaxed) < blocked
                && began.elapsed() < Duration::from_secs(5)
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            // An unbounded hand-over would run on past the bound.
            std::thread::sleep(Duration::from_millis(30));
            assert_eq!(
                returned.load(Ordering::Relaxed),
                blocked,
                "one on the commit thread, the queue full, the caller blocked"
            );
            drop(held);
            for done in caller.join().expect("caller") {
                block_on(done).expect("committed once the disk is free");
            }
        });
        assert_eq!(returned.load(Ordering::Relaxed), total);
        store.close().expect("close");
    }

    /// A read whose job panics names the fetch's own request, so the log can
    /// tie the loss to it, and the reads queued behind it are still answered.
    #[test]
    fn a_read_whose_job_panics_names_its_request_and_the_next_is_answered() {
        let dir = TempDir::new("lost");
        Container::create(dir.path(), ContainerOptions::default()).expect("create");
        let container = Container::open(dir.path()).expect("open");
        let pool = Arc::new(IoPool::new("test", 1, 4));
        // The one worker waits, then the job panics with a read queued.
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let panicking = pool
            .submit(move || -> Result<Asset, ContainerError> {
                let _ = gate.recv();
                panic!("deliberate: a read's job panics with a read queued")
            })
            .expect("submit");
        let source = LocalContainerSource::new(container, Arc::clone(&pool));
        let next = source.fetch(FetchRequest {
            id: AssetId::from_raw(9),
            request: RequestId(43),
            job: None,
            urgent: false,
        });
        drop(release);
        let lost = block_on(answered(AssetId::from_raw(8), 42, panicking)).err();
        assert!(
            matches!(lost, Some(StoreError::PoolLost { id, request: 42 }) if id == AssetId::from_raw(8)),
            "{lost:?}"
        );
        let next = block_on(next).err();
        assert!(
            matches!(next, Some(StoreError::NotFound { .. })),
            "{next:?}"
        );
    }
}
