use super::{CompositeSource, WriteThroughSource};
use crate::asset::{Asset, Completion, FetchRequest, Presence, Provenance, Verification};
use crate::error::StoreError;
use crate::pool::block_on;
use crate::source::{AssetSource, AssetStore, BoxFuture};
use eden_core::AssetId;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};
use std::time::Duration;

/// How long a batch is given to deliver before the test calls it serial.
/// Long enough that a loaded machine does not trip it; short enough that a
/// failing run finishes.
const BATCH_TIMEOUT: Duration = Duration::from_secs(10);

fn id(raw: u64) -> AssetId {
    AssetId::from_raw(raw)
}

fn asset(id: AssetId, bytes: &[u8]) -> Asset {
    Asset {
        id,
        bytes: Arc::from(bytes.to_vec().into_boxed_slice()),
        provenance: Provenance::Fixture,
        verification: Verification::Unchecked,
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What a [`BarrierSource`] has been asked for, and who is waiting.
#[derive(Debug, Default)]
struct Gate {
    seen: Vec<AssetId>,
    waiting: Vec<Waker>,
}

/// A source that answers **nothing** until `threshold` distinct ids have
/// been asked for.
///
/// **This is the control, and it tests simultaneity rather than a call
/// count.** A `fetch_many` that awaits each fetch in turn can never reach
/// the threshold: it is holding the only id it has asked for. One that
/// polls every fetch reaches it on the first pass. Asynchronous on
/// purpose -- a barrier that blocked the thread would wedge a *correct*
/// concurrent driver too, since it polls every slot on one thread.
#[derive(Debug)]
struct BarrierSource {
    entries: HashMap<AssetId, Vec<u8>>,
    threshold: usize,
    gate: Mutex<Gate>,
    fetches: AtomicUsize,
}

impl BarrierSource {
    fn new(entries: &[(u64, &[u8])], threshold: usize) -> Self {
        Self {
            entries: entries
                .iter()
                .map(|(raw, bytes)| (id(*raw), (*bytes).to_vec()))
                .collect(),
            threshold,
            gate: Mutex::new(Gate::default()),
            fetches: AtomicUsize::new(0),
        }
    }

    /// Records an arrival and says whether the barrier is open, parking
    /// `waker` if it is not.
    fn arrive(&self, want: AssetId, waker: &Waker) -> bool {
        let mut release = Vec::new();
        let open;
        {
            let mut gate = lock(&self.gate);
            if !gate.seen.contains(&want) {
                gate.seen.push(want);
            }
            open = gate.seen.len() >= self.threshold;
            if open {
                release = std::mem::take(&mut gate.waiting);
            } else {
                gate.waiting.push(waker.clone());
            }
        }
        // Outside the lock: a waker may poll inline, on this thread.
        for waker in release {
            waker.wake();
        }
        open
    }

    fn answer(&self, want: AssetId) -> Result<Asset, StoreError> {
        self.entries.get(&want).map_or(
            Err(StoreError::NotFound {
                id: want,
                origin: "barrier",
            }),
            |bytes| Ok(asset(want, bytes)),
        )
    }
}

impl AssetSource for BarrierSource {
    fn name(&self) -> &'static str {
        "barrier"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        self.fetches.fetch_add(1, Ordering::Relaxed);
        let want = req.id;
        Box::pin(std::future::poll_fn(move |cx| {
            if self.arrive(want, cx.waker()) {
                Poll::Ready(self.answer(want))
            } else {
                Poll::Pending
            }
        }))
    }

    fn probe(&self, _id: AssetId) -> Presence {
        Presence::Unknown
    }

    fn fetch_many(&self, ids: Vec<AssetId>, out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        crate::source::fetch_all_concurrently(self, ids, out)
    }
}

/// A source that holds nothing, so a chain falls through it.
#[derive(Debug)]
struct MissingSource;

impl AssetSource for MissingSource {
    fn name(&self) -> &'static str {
        "missing"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        crate::source::ready(Err(StoreError::NotFound {
            id: req.id,
            origin: "missing",
        }))
    }

    fn probe(&self, _id: AssetId) -> Presence {
        Presence::Absent
    }

    fn fetch_many(&self, ids: Vec<AssetId>, out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        crate::source::fetch_all_concurrently(self, ids, out)
    }
}

/// An [`AssetStore`] that records what it was told to keep.
#[derive(Debug, Default)]
struct RecordingStore {
    written: Mutex<Vec<AssetId>>,
}

impl AssetStore for RecordingStore {
    fn name(&self) -> &'static str {
        "recording"
    }

    fn put(&self, id: AssetId, _bytes: Arc<[u8]>) -> BoxFuture<'_, Result<(), StoreError>> {
        lock(&self.written).push(id);
        crate::source::ready(Ok(()))
    }
}

/// A store whose every `put` takes [`SlowStore::DELAY`], as a container
/// commit with its `fsync`s does.
#[derive(Debug, Default)]
struct SlowStore;

impl SlowStore {
    const DELAY: Duration = Duration::from_millis(30);
}

impl AssetStore for SlowStore {
    fn name(&self) -> &'static str {
        "slow"
    }

    fn put(&self, _id: AssetId, _bytes: Arc<[u8]>) -> BoxFuture<'_, Result<(), StoreError>> {
        std::thread::sleep(Self::DELAY);
        crate::source::ready(Ok(()))
    }
}

/// Fails on the commit not timed, or timed around the upstream fetch instead of
/// the `put`.
#[test]
fn the_commit_clock_grows_with_a_slow_store() {
    let barrier = Arc::new(BarrierSource::new(
        &[(1, b"one"), (2, b"two"), (3, b"three")],
        1,
    ));
    let upstream: Arc<dyn AssetSource> = barrier;
    let keeper: Arc<dyn AssetStore> = Arc::new(SlowStore);
    let clock = super::CommitClock::default();
    let through = WriteThroughSource::with_commit_clock(upstream, keeper, clock.clone());
    assert_eq!(through.commit_time(), Duration::ZERO);

    for raw in 1..=3 {
        block_on(through.fetch(FetchRequest::one_off(id(raw)))).expect("served");
    }
    assert!(
        through.commit_time() >= SlowStore::DELAY.saturating_mul(3),
        "{:?}",
        through.commit_time()
    );
    assert_eq!(clock.total(), through.commit_time(), "one shared total");
}

/// Drains `count` completions from a batch run on a worker thread, or
/// panics saying how many arrived.
///
/// **The worker is detached rather than scoped.** A serial implementation
/// does not fail here, it *parks forever*; a scoped thread would then hang
/// the test after its own panic, and a hung test binary is worse than a
/// failing one -- it holds the linker's output file on Windows. This is the
/// shape `net.rs`'s own batch control uses.
fn drain_batch(source: Arc<dyn AssetSource>, ids: Vec<AssetId>) -> Vec<Completion> {
    let count = ids.len();
    let (tx, rx) = std::sync::mpsc::sync_channel(count);
    std::thread::spawn(move || block_on(source.fetch_many(ids, tx)));

    let mut seen = Vec::new();
    for _ in 0..count {
        match rx.recv_timeout(BATCH_TIMEOUT) {
            Ok(completion) => seen.push(completion),
            // Both arms are the same failure. A timeout is the serial
            // implementation still holding the first id; a disconnect is
            // the worker having given up for the same reason.
            Err(
                std::sync::mpsc::RecvTimeoutError::Timeout
                | std::sync::mpsc::RecvTimeoutError::Disconnected,
            ) => panic!(
                "only {} of {count} completions arrived: the batch is serial, so the \
                 source is still waiting for ids that were never asked for",
                seen.len()
            ),
        }
    }
    seen
}

/// **THE SAME CONTROL FOR THE WRITE ARM**, and the assertion that every
/// fetched asset was still persisted.
///
/// Fails on the serial loop, exactly as above -- `only 0 of 3`. A write arm
/// that dropped a `put` under concurrency would pass the batch assertion and
/// fail the store's record, which is why both are here.
#[test]
fn a_write_through_batch_is_concurrent_and_still_persists_every_id() {
    let barrier = Arc::new(BarrierSource::new(
        &[(1, b"one"), (2, b"two"), (3, b"three")],
        3,
    ));
    let store = Arc::new(RecordingStore::default());
    let upstream: Arc<dyn AssetSource> = barrier.clone();
    let keeper: Arc<dyn AssetStore> = store.clone();
    let through: Arc<dyn AssetSource> = Arc::new(WriteThroughSource::new(upstream, keeper));

    let seen = drain_batch(through, vec![id(1), id(2), id(3)]);
    assert!(seen.iter().all(|completion| completion.result.is_ok()));

    let mut written: Vec<u64> = lock(&store.written).iter().map(|id| id.raw()).collect();
    written.sort_unstable();
    assert_eq!(
        written,
        vec![1, 2, 3],
        "every asset the batch fetched was persisted before its completion \
         was sent; only the ORDER of the puts is now unspecified"
    );
}

/// An id no source holds still reports, and does not hold up the ones that
/// do.
///
/// Fails on a driver that stops the batch at the first error, or one that
/// counts a failed slot as still pending -- either way `drain_batch` panics on
/// the count.
#[test]
fn a_failing_id_answers_alongside_the_ones_that_succeed() {
    let barrier = Arc::new(BarrierSource::new(&[(1, b"one")], 2));
    let upstream: Arc<dyn AssetSource> = barrier;
    let chain: Arc<dyn AssetSource> = Arc::new(CompositeSource::new(vec![
        Arc::new(MissingSource),
        upstream,
    ]));

    let seen = drain_batch(chain, vec![id(1), id(9)]);

    let served = seen.iter().filter(|c| c.result.is_ok()).count();
    let refused = seen.iter().filter(|c| c.result.is_err()).count();
    assert_eq!((served, refused), (1, 1));
    assert!(
        seen.iter()
            .find(|c| c.id == id(9))
            .is_some_and(|c| matches!(c.result, Err(StoreError::NotFound { .. }))),
        "the id nothing holds is a NotFound, not a stalled slot"
    );
}

/// Dropping the receiver ends the batch rather than running it out.
///
/// Fails on a driver that ignores a failed `send`.
#[test]
fn dropping_the_receiver_cancels_the_batch() {
    let barrier = Arc::new(BarrierSource::new(&[(1, b"one"), (2, b"two")], 1));
    let chain: Arc<dyn AssetSource> = Arc::new(CompositeSource::new(vec![barrier]));

    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let worker = std::thread::spawn(move || block_on(chain.fetch_many(vec![id(1), id(2)], tx)));
    drop(rx);
    // The batch returns rather than blocking on a send nobody will take.
    worker
        .join()
        .expect("the batch ended when its receiver did");
}

/// An empty batch is a batch: it completes, and it sends nothing.
#[test]
fn an_empty_batch_completes() {
    let barrier = Arc::new(BarrierSource::new(&[], 1));
    let chain: Arc<dyn AssetSource> = Arc::new(CompositeSource::new(vec![barrier]));
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    block_on(chain.fetch_many(Vec::new(), tx));
    assert!(
        rx.recv().is_err(),
        "nothing was sent and the sender is gone"
    );
}

/// **THE SHIPPED CHAIN, END TO END: a loader reading one id at a time,
/// through a prefetch, through a composite, reaches the bottom source with
/// every id at once.**
///
/// This is the configuration a developer with an imaged container runs —
/// `[local, write_through(network)]` — and it is the one the prefetch did
/// *not* help until this file changed: the batch was taken apart here,
/// one layer above the source that knows how to pipeline. Asserting the
/// two halves separately would leave exactly that gap untested, since each
/// half was correct on its own the whole time.
///
/// **(a) What input makes this fail?** Either half reverting: the serial
/// loop in this file, or a prefetch that issues per `fetch`. Restoring the
/// serial loops fails this with `only 0 of 3`. **The assertion that does the
/// work is the completion count inside `drain_batch`, reached through the
/// `with_prefetch` read loop**; the byte comparison only shows the right
/// answers came back. **(b) Could a CORRECT implementation make this fail?**
/// Only by exceeding [`BATCH_TIMEOUT`] polling three futures.
#[test]
fn a_prefetch_over_a_composite_reaches_the_source_with_the_whole_batch() {
    let barrier = Arc::new(BarrierSource::new(
        &[(1, b"one"), (2, b"two"), (3, b"three")],
        3,
    ));
    let store = Arc::new(RecordingStore::default());
    let upstream: Arc<dyn AssetSource> = barrier.clone();
    let keeper: Arc<dyn AssetStore> = store.clone();
    let through: Arc<dyn AssetSource> = Arc::new(WriteThroughSource::new(upstream, keeper));
    let chain = CompositeSource::new(vec![Arc::new(MissingSource), through]);

    let ids = vec![id(1), id(2), id(3)];

    // Run on a worker and wait with a timeout, for `drain_batch`'s reason:
    // against a serial batch this does not fail, it PARKS -- the read loop
    // waits on a warm id that is never delivered -- and a hung test binary
    // is worse than a failing one.
    let chain = Arc::new(chain);
    let (done, finished) = std::sync::mpsc::sync_channel(1);
    let wanted = ids.clone();
    std::thread::spawn(move || {
        let bytes = crate::prefetch::with_prefetch(&*chain, wanted.clone(), |source| {
            // One at a time, exactly as `load_scene`'s decode loop reads.
            wanted
                .iter()
                .map(|want| {
                    block_on(source.fetch(FetchRequest::one_off(*want)))
                        .map(|asset| asset.bytes.to_vec())
                        .map_err(|error| error.to_string())
                })
                .collect::<Vec<_>>()
        });
        drop(done.send(bytes));
    });
    let Ok(bytes) = finished.recv_timeout(BATCH_TIMEOUT) else {
        panic!(
            "the read loop never finished: the batch was taken apart, so the source \
             is still waiting for ids that were never asked for"
        )
    };

    assert_eq!(
        bytes,
        vec![
            Ok(b"one".to_vec()),
            Ok(b"two".to_vec()),
            Ok(b"three".to_vec())
        ],
        "the barrier only opens if all three ids reached it before any was served"
    );
    assert_eq!(
        lock(&store.written).len(),
        3,
        "and the write-through arm still kept every one of them"
    );
}

/// Serves every id at once.
#[derive(Debug)]
struct Echo;

impl AssetSource for Echo {
    fn name(&self) -> &'static str {
        "echo"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        crate::source::ready(Ok(asset(req.id, b"served")))
    }

    fn probe(&self, _id: AssetId) -> Presence {
        Presence::Unknown
    }

    fn fetch_many(&self, ids: Vec<AssetId>, out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        crate::source::fetch_all_concurrently(self, ids, out)
    }
}

/// File 1's stored form takes [`SlowForm::DELAY`] (a map's bloat reading
/// its models); every other one is quick.
#[derive(Debug)]
struct SlowForm;

impl SlowForm {
    const DELAY: Duration = Duration::from_millis(400);
}

impl super::StoredFormOf for SlowForm {
    fn stored(
        &self,
        id: AssetId,
        _served: &[u8],
        _upstream: &dyn AssetSource,
    ) -> Result<Option<Vec<u8>>, String> {
        if id == AssetId::from_raw(1) {
            std::thread::sleep(Self::DELAY);
        }
        Ok(Some(b"stored".to_vec()))
    }

    fn is_quick(&self, served: &[u8]) -> bool {
        let _ = served;
        false
    }
}

/// **A slow stored form does not hold up the fetches polled beside it** - it
/// runs on the write-through's own workers, and the bytes served are the stored
/// form. Fails on the stored form made where the fetch is polled: file 2 waits
/// out file 1's.
#[test]
fn a_slow_stored_form_runs_off_the_fetches_polled_beside_it() {
    let store = Arc::new(RecordingStore::default());
    let source = WriteThroughSource::new(Arc::new(Echo), Arc::<RecordingStore>::clone(&store))
        .with_stored_form(Some(Arc::new(SlowForm)));
    let mut slow = source.fetch(FetchRequest::one_off(id(1)));
    let mut quick = source.fetch(FetchRequest::one_off(id(2)));
    let mut cx = std::task::Context::from_waker(Waker::noop());
    let started = std::time::Instant::now();
    let mut slow_done = None;
    let quick_done = loop {
        if slow_done.is_none()
            && let Poll::Ready(r) = slow.as_mut().poll(&mut cx)
        {
            slow_done = Some(r);
        }
        if let Poll::Ready(r) = quick.as_mut().poll(&mut cx) {
            break r;
        }
        assert!(
            started.elapsed() < BATCH_TIMEOUT,
            "the quick fetch never finished"
        );
        std::thread::yield_now();
    };
    assert!(
        started.elapsed() < SlowForm::DELAY,
        "file 2 waited out file 1's stored form: {:?}",
        started.elapsed()
    );
    assert!(slow_done.is_none(), "file 1 still on its worker");
    assert_eq!(&*quick_done.expect("stored").bytes, b"stored");
    let slow = block_on(slow).expect("file 1 stored");
    assert_eq!(&*slow.bytes, b"stored");
    assert_eq!(lock(&store.written).len(), 2);
}
