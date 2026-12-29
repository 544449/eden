use super::{NAME, PrefetchSource, lock, with_prefetch};
use crate::asset::{Asset, Completion, FetchRequest, Presence, Provenance, Verification};
use crate::error::StoreError;
use crate::pool::tests::within_watchdog;
use crate::pool::{IoPool, block_on};
use crate::source::{AssetSource, BoxFuture, fetch_all_concurrently};
use eden_core::AssetId;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Condvar, Mutex};
use std::task::Poll;
use std::time::Duration;

/// How long a barrier waits before deciding the ids it wanted are not
/// coming. Long enough that a loaded machine does not trip it, short
/// enough that a failing run finishes.
const BARRIER_TIMEOUT: Duration = Duration::from_secs(10);

fn id(raw: u64) -> AssetId {
    AssetId::from_raw(raw)
}

fn asset(id: AssetId, bytes: &[u8]) -> Asset {
    Asset {
        id,
        bytes: std::sync::Arc::from(bytes.to_vec().into_boxed_slice()),
        provenance: Provenance::Fixture,
        verification: Verification::Unchecked,
    }
}

/// A source that counts what reaches it and refuses to answer a single
/// `fetch` until `threshold` distinct ids have been asked for.
///
/// **The threshold is the control.** A caller that fetches one id, waits,
/// and only then asks for the next can never reach it: it blocks on the
/// first. A caller that puts every id in flight first passes it
/// immediately. That is a property of simultaneity, which a call count
/// alone cannot prove.
///
/// **It blocks its caller's THREAD, so nothing that polls many futures on
/// one thread may sit above it.** Every use here reaches it through
/// `fetch_many`, which records the whole batch in one call, or through a
/// single `fetch`. `write_through.rs`'s barrier is the asynchronous
/// version, and that is the one to copy for a test with a
/// `CompositeSource` in it — `fetch_all_concurrently` would spend this
/// one's whole timeout on the first slot.
#[derive(Debug)]
struct BarrierSource {
    entries: HashMap<AssetId, Vec<u8>>,
    /// Ids the source has been asked for, and the condvar that announces
    /// a new one.
    asked: Mutex<Vec<AssetId>>,
    arrived: Condvar,
    threshold: usize,
    /// One per `fetch`. This is the round-trip count.
    fetches: AtomicUsize,
    /// One per `fetch_many`, whatever its size. On the wire this is one
    /// round trip: the ids go out in flushes with every one of them
    /// outstanding at once.
    batches: AtomicUsize,
}

impl BarrierSource {
    fn new(entries: &[(u64, &[u8])], threshold: usize) -> Self {
        Self {
            entries: entries
                .iter()
                .map(|(raw, bytes)| (id(*raw), (*bytes).to_vec()))
                .collect(),
            asked: Mutex::new(Vec::new()),
            arrived: Condvar::new(),
            threshold,
            fetches: AtomicUsize::new(0),
            batches: AtomicUsize::new(0),
        }
    }

    /// Records the ids and blocks until `threshold` distinct ones have
    /// been seen. Returns whether the barrier was reached.
    fn record(&self, ids: &[AssetId]) -> bool {
        let mut asked = self.asked.lock().expect("the barrier lock is not poisoned");
        for id in ids {
            if !asked.contains(id) {
                asked.push(*id);
            }
        }
        self.arrived.notify_all();
        let (asked, timeout) = self
            .arrived
            .wait_timeout_while(asked, BARRIER_TIMEOUT, |asked| asked.len() < self.threshold)
            .expect("the barrier lock is not poisoned");
        drop(asked);
        !timeout.timed_out()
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

    fn fetches(&self) -> usize {
        self.fetches.load(Ordering::Relaxed)
    }

    fn batches(&self) -> usize {
        self.batches.load(Ordering::Relaxed)
    }
}

impl AssetSource for BarrierSource {
    fn name(&self) -> &'static str {
        "barrier"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        self.fetches.fetch_add(1, Ordering::Relaxed);
        Box::pin(async move {
            if self.record(&[req.id]) {
                self.answer(req.id)
            } else {
                Err(StoreError::Unavailable { origin: "barrier" })
            }
        })
    }

    fn probe(&self, _id: AssetId) -> Presence {
        Presence::Unknown
    }

    fn fetch_many(&self, ids: Vec<AssetId>, out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        self.batches.fetch_add(1, Ordering::Relaxed);
        Box::pin(async move {
            let reached = self.record(&ids);
            for id in ids {
                let req = FetchRequest::one_off(id);
                let result = if reached {
                    self.answer(id)
                } else {
                    Err(StoreError::Unavailable { origin: "barrier" })
                };
                if out
                    .send(Completion {
                        id,
                        request: req.request,
                        result,
                    })
                    .is_err()
                {
                    return;
                }
            }
        })
    }
}

/// A source whose `fetch_many` answers nothing at all, and whose `fetch`
/// always works. The workspace has one of these in `eden-client`'s tests.
#[derive(Debug, Default)]
struct SilentBatchSource {
    fetches: AtomicUsize,
}

impl AssetSource for SilentBatchSource {
    fn name(&self) -> &'static str {
        "silent-batch"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        self.fetches.fetch_add(1, Ordering::Relaxed);
        let id = req.id;
        Box::pin(async move { Ok(asset(id, b"served by fetch")) })
    }

    fn probe(&self, _id: AssetId) -> Presence {
        Presence::Unknown
    }

    fn fetch_many(&self, _ids: Vec<AssetId>, _out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

/// A source that answers one completion for an id nobody asked for.
#[derive(Debug)]
struct ForeignCompletionSource;

impl AssetSource for ForeignCompletionSource {
    fn name(&self) -> &'static str {
        "foreign"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        let id = req.id;
        Box::pin(async move { Ok(asset(id, b"from fetch")) })
    }

    fn probe(&self, _id: AssetId) -> Presence {
        Presence::Unknown
    }

    fn fetch_many(&self, ids: Vec<AssetId>, out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            for id in ids {
                // The id it was asked for, plus one it was not.
                for answered in [id, AssetId::from_raw(0xdead_beef)] {
                    let req = FetchRequest::one_off(answered);
                    if out
                        .send(Completion {
                            id: answered,
                            request: req.request,
                            result: Ok(asset(answered, b"batched")),
                        })
                        .is_err()
                    {
                        return;
                    }
                }
            }
        })
    }
}

/// Ids a test has opened, for jobs that wait on them.
#[derive(Debug, Default)]
struct Gates {
    open: Mutex<HashSet<AssetId>>,
    changed: Condvar,
}

impl Gates {
    fn open(&self, id: AssetId) {
        lock(&self.open).insert(id);
        self.changed.notify_all();
    }

    /// Blocks until `id` is open, or for `limit`.
    fn pass(&self, id: AssetId, limit: Duration) {
        let open = lock(&self.open);
        drop(
            self.changed
                .wait_timeout_while(open, limit, |open| !open.contains(&id)),
        );
    }
}

/// The retail chain's shape: `fetch` submits to a pool from INSIDE its
/// future (a `CompositeSource` calls its container leg's `fetch` on first
/// poll) and the batch is `fetch_all_concurrently`. One worker and one
/// queue slot, so the third submit of a batch blocks the issuer.
#[derive(Debug)]
struct PooledSource {
    pool: IoPool,
    gates: Arc<Gates>,
    submits: Mutex<usize>,
    submitted: Condvar,
}

impl PooledSource {
    fn new() -> Self {
        Self {
            pool: IoPool::new("test-io", 1, 1),
            gates: Arc::default(),
            submits: Mutex::new(0),
            submitted: Condvar::new(),
        }
    }

    fn wait_for_submits(&self, n: usize) {
        let submits = lock(&self.submits);
        drop(
            self.submitted
                .wait_timeout_while(submits, BARRIER_TIMEOUT, |s| *s < n),
        );
    }
}

impl AssetSource for PooledSource {
    fn name(&self) -> &'static str {
        "pooled"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        let id = req.id;
        Box::pin(async move {
            {
                let mut submits = lock(&self.submits);
                *submits = submits.saturating_add(1);
            }
            self.submitted.notify_all();
            let gates = Arc::clone(&self.gates);
            let job = self
                .pool
                .submit(move || {
                    gates.pass(id, BARRIER_TIMEOUT);
                    asset(id, b"pooled")
                })
                .map_err(|_| StoreError::PoolShutDown)?;
            job.await
                .map_err(|_| StoreError::PoolLost { id, request: 0 })
        })
    }

    fn probe(&self, _id: AssetId) -> Presence {
        Presence::Unknown
    }

    fn fetch_many(&self, ids: Vec<AssetId>, out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        fetch_all_concurrently(self, ids, out)
    }
}

/// **The eden-cli hang, reproduced.** The issuer is blocked in the third
/// `submit` (worker busy with 1, 2 queued) when 1 completes; its wake lands
/// while the thread is parked inside the channel, which swallows it. The pass
/// then ends with the batch's parent waker spent, so 2 and 3 complete into a
/// queue nobody polls: at the hang every pool worker is idle, the drain waits
/// in `recv` and the consumer waits on 2.
///
/// Fails on a park-based `block_on` (watchdog). The sleeps only order the
/// steps; a slow machine can make this pass wrongly, never fail wrongly.
#[test]
fn a_completion_that_lands_while_the_issuer_blocks_in_submit_is_delivered() {
    let delivered = within_watchdog("with_prefetch over a blocking submit", || {
        let source = PooledSource::new();
        with_prefetch(&source, vec![id(1), id(2), id(3)], |prefetch| {
            source.wait_for_submits(3);
            std::thread::sleep(Duration::from_millis(100));
            source.gates.open(id(1));
            let first = fetch_one(prefetch, id(1)).is_ok();
            std::thread::sleep(Duration::from_millis(100));
            source.gates.open(id(2));
            source.gates.open(id(3));
            first
                && [id(2), id(3)]
                    .iter()
                    .all(|want| fetch_one(prefetch, *want).is_ok())
        })
    });
    assert!(delivered, "every warmed id served");
}

/// A source whose batch never answers and never wakes its driver, and
/// says when the driver has polled it.
#[derive(Debug, Default)]
struct NeverSource {
    polled: AtomicBool,
}

impl NeverSource {
    fn wait_until_polled(&self) {
        let start = std::time::Instant::now();
        while !self.polled.load(Ordering::Acquire) && start.elapsed() < BARRIER_TIMEOUT {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

impl AssetSource for NeverSource {
    fn name(&self) -> &'static str {
        "never"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        let id = req.id;
        Box::pin(async move { Ok(asset(id, b"fetched")) })
    }

    fn probe(&self, _id: AssetId) -> Presence {
        Presence::Unknown
    }

    fn fetch_many(&self, _ids: Vec<AssetId>, _out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        Box::pin(std::future::poll_fn(|_| {
            self.polled.store(true, Ordering::Release);
            Poll::Pending
        }))
    }
}

/// Cancellation reaches a driver parked on a future that will never wake
/// it: dropping the source must wake the driver's own `block_on`, not
/// merely unpark its thread. The consumer waits for the driver's first
/// poll, so the cancel cannot be caught by that poll instead.
#[test]
fn a_batch_that_never_answers_is_cancelled_when_the_consumer_returns() {
    let out = within_watchdog("cancelling a silent batch", || {
        let source = NeverSource::default();
        with_prefetch(&source, vec![id(1)], |_| {
            source.wait_until_polled();
            // Past the store into `driver`, which precedes the poll.
            std::thread::sleep(Duration::from_millis(50));
            "done"
        })
    });
    assert_eq!(out, "done");
}

/// Fails every id of its batch, then holds the batch open until released.
#[derive(Debug, Default)]
struct FailThenHoldSource {
    hold: Gates,
}

impl AssetSource for FailThenHoldSource {
    fn name(&self) -> &'static str {
        "fail-then-hold"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        let id = req.id;
        Box::pin(async move { Ok(asset(id, b"re-fetched")) })
    }

    fn probe(&self, _id: AssetId) -> Presence {
        Presence::Unknown
    }

    fn fetch_many(&self, ids: Vec<AssetId>, out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            for id in ids {
                let req = FetchRequest::one_off(id);
                let failed = Completion {
                    id,
                    request: req.request,
                    result: Err(StoreError::NotFound { id, origin: "hold" }),
                };
                if out.send(failed).is_err() {
                    return;
                }
            }
            // Longer than the watchdog: a consumer waiting on this batch
            // to end is a deadlock, not a slow test.
            self.hold.pass(AssetId::from_raw(0), Duration::from_mins(1));
        })
    }
}

/// The module docs' second outcome while the batch is STILL OPEN: the
/// failed id's error is served once, and a second ask re-fetches at once
/// instead of waiting on a completion the batch already delivered.
#[test]
fn a_failed_id_asked_again_mid_batch_re_fetches_without_waiting() {
    let (first, second) = within_watchdog("a second ask for a failed id", || {
        let source = FailThenHoldSource::default();
        with_prefetch(&source, vec![id(7)], |prefetch| {
            let first = fetch_one(prefetch, id(7)).map_err(|e| e.to_string());
            let second = fetch_one(prefetch, id(7)).map(|a| a.bytes.to_vec());
            source.hold.open(AssetId::from_raw(0));
            (first, second)
        })
    });
    assert!(
        first.unwrap_err().contains("not found"),
        "the batch's error"
    );
    assert_eq!(second.expect("re-fetched"), b"re-fetched".to_vec());
}

fn fetch_one(source: &PrefetchSource<'_>, want: AssetId) -> Result<Asset, StoreError> {
    block_on(source.fetch(FetchRequest::one_off(want)))
}

/// **THE POSITIVE CONTROL.** Every warmed id is in flight before the first
/// one is read back, and the inner source sees **one batch and no
/// `fetch`**.
///
/// **(a) What input makes this fail?** A decorator that issues the ids
/// lazily, one per `fetch`. With `claim` returning `Claim::Miss`
/// unconditionally it fails on `fetches() == 0`: the barrier is still reached,
/// because the batch still goes out, so the *count* is what discriminates and
/// the byte assertions do not. A decorator that issued nothing at all would
/// fail the barrier instead. **(b) Could a CORRECT implementation make this
/// fail?** Only by taking longer than [`BARRIER_TIMEOUT`] to issue three ids on
/// one thread.
#[test]
fn every_warmed_id_is_in_flight_before_the_first_is_read() {
    let source = BarrierSource::new(&[(1, b"one"), (2, b"two"), (3, b"three")], 3);
    let ids = vec![id(1), id(2), id(3)];

    let bytes = with_prefetch(&source, ids.clone(), |prefetch| {
        // Read back one at a time, exactly as a decode loop does.
        ids.iter()
            .map(|want| {
                fetch_one(prefetch, *want)
                    .map(|asset| asset.bytes.to_vec())
                    .map_err(|error| error.to_string())
            })
            .collect::<Vec<_>>()
    });

    assert_eq!(
        bytes,
        vec![
            Ok(b"one".to_vec()),
            Ok(b"two".to_vec()),
            Ok(b"three".to_vec())
        ]
    );
    assert_eq!(source.batches(), 1, "one batch, not one per id");
    assert_eq!(
        source.fetches(),
        0,
        "a warmed id must not reach the inner source's single fetch"
    );
}

/// An id nobody warmed is served by the inner source, not refused.
#[test]
fn an_unwarmed_id_falls_through_to_the_inner_source() {
    let source = BarrierSource::new(&[(1, b"one"), (9, b"nine")], 1);
    let (warmed, unwarmed) = with_prefetch(&source, vec![id(1)], |prefetch| {
        (
            fetch_one(prefetch, id(1)).map(|a| a.bytes.to_vec()),
            fetch_one(prefetch, id(9)).map(|a| a.bytes.to_vec()),
        )
    });
    assert_eq!(warmed.expect("warmed"), b"one".to_vec());
    assert_eq!(unwarmed.expect("unwarmed"), b"nine".to_vec());
    assert_eq!(source.batches(), 1);
    assert_eq!(source.fetches(), 1, "only the id that was not warmed");
}

/// A warmed id the batch could not serve reports the batch's own error,
/// and asking again re-fetches rather than repeating an error it cannot
/// clone.
#[test]
fn a_failed_id_reports_its_error_once_and_then_re_fetches() {
    let source = BarrierSource::new(&[(1, b"one")], 1);
    let (first, second) = with_prefetch(&source, vec![id(7)], |prefetch| {
        (
            fetch_one(prefetch, id(7)).map_err(|e| e.to_string()),
            fetch_one(prefetch, id(7)).map_err(|e| e.to_string()),
        )
    });
    assert!(
        first.unwrap_err().contains("not found"),
        "the batch's own error reaches the first caller"
    );
    assert!(second.is_err(), "the second ask fails too, from the source");
    assert_eq!(source.fetches(), 1, "the second ask is the re-fetch");
}

/// A repeat ask for a landed id costs no second round trip.
///
/// This is the scene loader's shape: it fetches a model, decodes its
/// geometry, and fetches the same bytes again for the lights.
#[test]
fn a_second_ask_for_a_landed_id_is_free() {
    let source = BarrierSource::new(&[(1, b"one")], 1);
    let count = with_prefetch(&source, vec![id(1)], |prefetch| {
        (0..5)
            .filter(|_| fetch_one(prefetch, id(1)).is_ok())
            .count()
    });
    assert_eq!(count, 5);
    assert_eq!(source.batches(), 1);
    assert_eq!(source.fetches(), 0, "five reads, no second round trip");
}

/// A source whose `fetch_many` delivers nothing leaves every id to the
/// ordinary `fetch` path. Never a hang, never an error.
#[test]
fn a_batch_that_delivers_nothing_still_serves_every_id() {
    let source = SilentBatchSource::default();
    let served = with_prefetch(&source, vec![id(1), id(2)], |prefetch| {
        [id(1), id(2)]
            .into_iter()
            .filter(|want| fetch_one(prefetch, *want).is_ok())
            .count()
    });
    assert_eq!(served, 2);
    assert_eq!(
        source.fetches.load(Ordering::Relaxed),
        2,
        "both fell through to fetch, which is the round trip not saved"
    );
}

/// A completion for an id nobody warmed is dropped rather than stored.
///
/// **This is the memory bound, asserted.** The map cannot grow past the
/// warm list however the inner source behaves, so a source answering ids
/// that were never requested cannot make a prefetch unbounded.
#[test]
fn a_completion_for_an_unwarmed_id_is_not_kept() {
    let source = ForeignCompletionSource;
    let kept = with_prefetch(&source, vec![id(1)], |prefetch| {
        // The warmed id landed...
        let warmed = fetch_one(prefetch, id(1)).is_ok();
        // ...and the id the source volunteered was not stored, which is
        // visible as the map's size, not as an error: fetching it works,
        // through the inner source.
        let held = lock(&prefetch.shared.landing).ready.len();
        (warmed, held)
    });
    assert_eq!(kept, (true, 1), "one entry: the id that was warmed");
}

/// Dropping the source while ids are still in flight does not hang, and
/// the scope still joins.
#[test]
fn a_consumer_that_reads_nothing_still_returns() {
    let source = BarrierSource::new(&[(1, b"one"), (2, b"two")], 2);
    let out = with_prefetch(&source, vec![id(1), id(2)], |_| "read nothing");
    assert_eq!(out, "read nothing");
    assert_eq!(source.batches(), 1);
}

/// `probe` says `Present` for what has landed and defers otherwise.
#[test]
fn probe_answers_present_only_for_what_has_landed() {
    let source = BarrierSource::new(&[(1, b"one")], 1);
    with_prefetch(&source, vec![id(1)], |prefetch| {
        assert!(fetch_one(prefetch, id(1)).is_ok());
        assert_eq!(prefetch.probe(id(1)), Presence::Present);
        // The inner source's answer, unchanged.
        assert_eq!(prefetch.probe(id(2)), Presence::Unknown);
        assert_eq!(prefetch.name(), NAME);
        assert_eq!(prefetch.inner().name(), "barrier");
    });
}

/// `fetch_many` through the decorator serves what landed and delegates the
/// rest as one batch, not as one fetch per id.
#[test]
fn a_batch_through_the_decorator_delegates_once() {
    let source = BarrierSource::new(&[(1, b"one"), (2, b"two"), (3, b"three")], 1);
    let seen = with_prefetch(&source, vec![id(1)], |prefetch| {
        let (tx, rx) = std::sync::mpsc::sync_channel(3);
        block_on(prefetch.fetch_many(vec![id(1), id(2), id(3)], tx));
        let mut ids: Vec<u64> = rx.iter().map(|c| c.id.raw()).collect();
        ids.sort_unstable();
        ids
    });
    assert_eq!(seen, vec![1, 2, 3]);
    assert_eq!(source.batches(), 2, "the warm batch, then one delegation");
    assert_eq!(source.fetches(), 0);
}
