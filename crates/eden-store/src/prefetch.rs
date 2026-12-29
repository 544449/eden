//! Ask for a batch of ids **before** the first of them is needed.
//!
//! The batch contract. Eden-original; no reference-project provenance.
//!
//! # The latency this exists to remove
//!
//! Retail holds **exactly one** file connection — it races up to five connects
//! and then the active server pick disconnects every other one — so the twelve
//! `File1..File12` names are availability, not bandwidth.
//! What retail does that a naive client does
//! not is **pipeline**: it flushes many ids per type-3 message and pairs each
//! answer to its request by the *echoed id*, never by arrival order. Many ids
//! are outstanding on that one connection at once.
//!
//! Eden's protocol layer already does this, and [`AssetSource::fetch_many`] is
//! the seam that reaches it. What was missing was a *caller* that asks for more
//! than one thing at a time: a loader that fetches one id, decodes it, then
//! asks for the next pays one round trip per asset. Measured on Chapter 1 of
//! the retail archive: **27 of them**, now 2
//! (`eden-client`'s `a_real_chapter_one_load_costs_two_batches_and_no_single_fetch`).
//!
//! **This type does not change the decode loop.** It wraps a source, is handed
//! the ids that loop is going to ask for, issues them all as one batch on a
//! worker thread, and serves each [`AssetSource::fetch`] out of what has
//! landed. The loop still reads one id at a time; the round trips have already
//! happened.
//!
//! # What it costs, stated rather than discovered later
//!
//! **Memory is bounded by the warm list and by nothing else.** The map holds
//! at most one entry per id passed to [`with_prefetch`] — 25 for a Chapter 1
//! load — and a completion for an id that was *not* asked for is counted and
//! dropped rather than stored, so a misbehaving source cannot grow it. The
//! bound is therefore *"the assets the caller named"*, and a caller wanting a
//! smaller one warms fewer ids, which is a decision only it can make.
//!
//! Successes are **kept** after being served, so the second ask for one id
//! costs nothing. That is not a cache in the storage sense — it is
//! the batch's own result, held for exactly as long as the batch's consumer
//! runs, and dropped with it.
//!
//! # Three ordinary outcomes, none of them an error
//!
//! - **A miss.** An id nobody warmed goes straight to the inner source, as if
//!   this type were not there.
//! - **A failure.** The batch's own error is served to the first caller that
//!   asks. [`StoreError`] is not `Clone`, so a *second* ask for a failed id is
//!   a miss and re-fetches — which is what a caller that retries would have
//!   done anyway.
//! - **A warm id the batch never delivers.** A source whose `fetch_many`
//!   answers nothing at all — there is one in this workspace's tests — leaves
//!   every waiter to fall through to [`AssetSource::fetch`]. The cost is the
//!   round trip the prefetch failed to save. It is never a hang and never an
//!   error.
//!
//! # Threading
//!
//! **Two scoped threads per batch**, for the batch's lifetime: one issues the
//! [`AssetSource::fetch_many`] and one drains its completions. Scoped, so the
//! borrowed source needs no `Arc` and neither thread can outlive the data it
//! reads — [`with_prefetch`] joins both before returning, on the panicking
//! path too.
//!
//! **The drain is a separate thread and not a poll-and-`try_recv` loop, and
//! that is a correctness decision rather than a stylistic one.** A source
//! sends its completions from inside its own `poll`, so a driver that polled
//! and drained on one thread could not drain a `send` that is *currently
//! blocking* — and one that sends more completions than the batch has ids
//! would wedge that thread forever, taking the scope's join with it. A
//! continuously draining thread turns that same contract violation into a
//! counted, discarded message. The workspace has no source that does it; the
//! failure was reachable, was measured, and is what this shape costs a thread
//! to remove.
//!
//! **Cancellation is best-effort.** Dropping the [`PrefetchSource`] asks the
//! driver to stop and wakes it, but a driver blocked inside the inner
//! source's own future stops when *that* future does. The bound is therefore
//! the inner source's, not this type's: [`crate::NetworkSource`]'s stall budget
//! for the wire, and immediate for anything local.

use crate::asset::{Asset, Completion, FetchRequest, Presence};
use crate::error::StoreError;
use crate::pool::{Completion as OneshotRecv, Sender as OneshotSend, block_on, oneshot};
use crate::source::{AssetSource, BoxFuture, ready};
use eden_core::AssetId;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Poll, Waker};

/// This source's name, in logs and in [`AssetSource::name`].
const NAME: &str = "prefetch";

/// How many completions may sit between the issuing thread and the drain.
///
/// **Backpressure, not a buffer.** The drain thread runs continuously, so a
/// full channel only slows the issuer down for as long as it takes to record
/// one completion. Sizing it to the batch instead would allocate for nothing
/// and would still not bound a source that over-sends — see the module docs.
const DELIVERY_DEPTH: usize = 16;

/// What one warmed id turned into.
#[derive(Debug)]
enum Landed {
    /// It arrived. Kept after being served, so a repeat ask is free.
    Ready(Asset),
    /// It failed. Served **once**, because [`StoreError`] is not `Clone`.
    Failed(StoreError),
}

/// What a waiter is handed when its id lands.
///
/// `None` is *"this batch will not deliver it"* — a driver that finished
/// without answering, or one that was cancelled — and it sends the waiter to
/// the inner source rather than turning into an error. See the module docs'
/// third ordinary outcome.
type Delivery = Option<Result<Asset, StoreError>>;

/// Everything the driver thread and the callers share.
#[derive(Debug)]
struct Shared {
    landing: Mutex<Landing>,
    /// The waker of the driver's last poll, so a cancelling caller can wake
    /// it. A waker, not the thread: `block_on` does not sleep on the thread's
    /// park token. `None` until the driver first polls.
    driver: Mutex<Option<Waker>>,
    cancelled: AtomicBool,
}

/// The batch's state. Guarded by one mutex, never held across IO.
#[derive(Debug, Default)]
struct Landing {
    /// The ids this batch was asked to warm. An id outside it is never
    /// stored, which is what bounds the map.
    wanted: HashSet<AssetId>,
    /// What has arrived.
    ready: HashMap<AssetId, Landed>,
    /// Callers waiting on an id that is in flight.
    waiters: HashMap<AssetId, Vec<OneshotSend<Delivery>>>,
    /// The driver has stopped. Nothing more will land, so every subsequent
    /// ask is a miss.
    finished: bool,
}

/// What one [`AssetSource::fetch`] found when it looked.
enum Claim {
    /// Already here.
    Landed(Result<Asset, StoreError>),
    /// In flight; the driver answers through this.
    Waiting(OneshotRecv<Delivery>),
    /// Not this batch's business. Go to the inner source.
    Miss,
}

/// How a batch ended, for one log line.
#[derive(Debug, Default)]
struct Counts {
    ready: usize,
    failed: usize,
    /// Completions for ids nobody warmed. Always zero against a source that
    /// keeps `fetch_many`'s contract; counted rather than asserted because a
    /// wrong id is the inner source's defect, not a reason to refuse a load.
    foreign: usize,
}

/// A source that has already asked for what it is about to be asked for.
///
/// Built by [`with_prefetch`], which is also what bounds its lifetime: the
/// driver thread is joined when that function returns.
#[derive(Debug)]
pub struct PrefetchSource<'a> {
    inner: &'a (dyn AssetSource + 'a),
    shared: Arc<Shared>,
}

impl PrefetchSource<'_> {
    /// The inner source this one warms.
    ///
    /// For a caller that wants to reach past the batch deliberately — a probe
    /// of something it knows was not warmed, say. Going through
    /// [`AssetSource::fetch`] is right for everything else.
    #[must_use]
    pub const fn inner(&self) -> &dyn AssetSource {
        self.inner
    }

    /// Looks the id up, registering a waiter if it is in flight.
    ///
    /// The lock is held for a map lookup and nothing else — never across the
    /// inner source's IO, and never across a [`OneshotSend::send`], which can
    /// poll a waiting future on the calling thread and would re-enter here.
    fn claim(&self, id: AssetId) -> Claim {
        let mut landing = lock(&self.shared.landing);
        if let Some(landed) = landing.ready.remove(&id) {
            return match landed {
                Landed::Ready(asset) => {
                    // Put back, so a second ask for one id — the scene loader
                    // reads a model's lights out of bytes it has already
                    // decoded once — costs no second round trip.
                    landing.ready.insert(id, Landed::Ready(asset.clone()));
                    Claim::Landed(Ok(asset))
                }
                // Served once and not kept: `StoreError` is not `Clone`, and
                // inventing a second error to stand in for it would report a
                // failure this batch never had. Dropped from `wanted` too, so
                // the next ask is a miss rather than a waiter on a completion
                // that has already come.
                Landed::Failed(error) => {
                    landing.wanted.remove(&id);
                    Claim::Landed(Err(error))
                }
            };
        }
        if landing.finished || !landing.wanted.contains(&id) {
            return Claim::Miss;
        }
        let (sender, receiver) = oneshot();
        landing.waiters.entry(id).or_default().push(sender);
        Claim::Waiting(receiver)
    }
}

impl Drop for PrefetchSource<'_> {
    /// Asks the driver to stop.
    ///
    /// Best-effort by construction — see the module docs. The wake is what
    /// makes it prompt when the driver is idle; a driver inside the inner
    /// source's future stops when that future does.
    fn drop(&mut self) {
        self.shared.cancelled.store(true, Ordering::Release);
        let driver = lock(&self.shared.driver).take();
        if let Some(waker) = driver {
            waker.wake();
        }
    }
}

impl AssetSource for PrefetchSource<'_> {
    fn name(&self) -> &'static str {
        NAME
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        match self.claim(req.id) {
            Claim::Landed(result) => ready(result),
            Claim::Waiting(waiting) => Box::pin(async move {
                match waiting.await {
                    Ok(Some(result)) => result,
                    // The batch will not deliver it, or the driver died
                    // holding it. Both are the module docs' third ordinary
                    // outcome: pay the round trip this was meant to save.
                    Ok(None) | Err(_) => self.inner.fetch(req).await,
                }
            }),
            Claim::Miss => self.inner.fetch(req),
        }
    }

    fn probe(&self, id: AssetId) -> Presence {
        // A landed asset is definitely here and `fetch` will not go to the
        // network for it, which is exactly what `Present` claims. Everything
        // else is the inner source's answer unchanged -- including
        // `Unknown` for an id still in flight, because "cannot say without
        // doing the work" is the honest answer while it is on the wire.
        if matches!(
            lock(&self.shared.landing).ready.get(&id),
            Some(Landed::Ready(_))
        ) {
            return Presence::Present;
        }
        self.inner.probe(id)
    }

    /// Serves what this batch has and delegates the rest as **one** batch.
    ///
    /// An id already in flight here is awaited rather than delegated: it is
    /// outstanding on the connection either way, so waiting for it costs no
    /// round trip, and re-requesting it would cost one.
    fn fetch_many(&self, ids: Vec<AssetId>, out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            let mut delegate = Vec::new();
            for id in ids {
                let req = FetchRequest::one_off(id);
                let served = match self.claim(id) {
                    Claim::Landed(result) => Some(result),
                    Claim::Waiting(waiting) => match waiting.await {
                        Ok(Some(result)) => Some(result),
                        Ok(None) | Err(_) => None,
                    },
                    Claim::Miss => None,
                };
                match served {
                    Some(result) => {
                        if out
                            .send(Completion {
                                id,
                                request: req.request,
                                result,
                            })
                            .is_err()
                        {
                            return; // the receiver dropped: the batch is cancelled
                        }
                    }
                    None => delegate.push(id),
                }
            }
            if !delegate.is_empty() {
                self.inner.fetch_many(delegate, out).await;
            }
        })
    }
}

/// Runs `work` against a source that has already asked for `ids`.
///
/// The ids go out as one [`AssetSource::fetch_many`] on a worker thread before
/// `work` starts, and `work` reads them back one at a time through the
/// ordinary [`AssetSource`] seam. Duplicates in `ids` are collapsed, and the
/// **order is kept**: [`crate::NetworkSource`] delivers a batch in submission
/// order, so warming in the order the consumer will read is what lets its
/// decode overlap the rest of the download.
///
/// The worker is joined before this returns, including when `work` panics.
///
/// # Panics
///
/// Only by propagating a panic from `work`, and the worker is joined first.
pub fn with_prefetch<'a, T>(
    inner: &'a (dyn AssetSource + 'a),
    ids: Vec<AssetId>,
    work: impl FnOnce(&PrefetchSource<'a>) -> T,
) -> T {
    // Deduplicated in place rather than through a set, because the batch's
    // ORDER is load-bearing and a `HashSet` would not keep it.
    let mut wanted = HashSet::with_capacity(ids.len());
    let mut batch = Vec::with_capacity(ids.len());
    for id in ids {
        if wanted.insert(id) {
            batch.push(id);
        }
    }

    let shared = Arc::new(Shared {
        landing: Mutex::new(Landing {
            wanted,
            ..Landing::default()
        }),
        driver: Mutex::new(None),
        cancelled: AtomicBool::new(false),
    });

    std::thread::scope(|scope| {
        let requested = batch.len();
        let (tx, rx) = sync_channel::<Completion>(DELIVERY_DEPTH);

        // The drain is started FIRST and is what calls `finish`, so every
        // path below ends with the batch closed: if the issuer never starts,
        // its sender is dropped with its closure, the drain's `recv` ends at
        // once, and every ask becomes a miss.
        let collector = Arc::clone(&shared);
        let draining = std::thread::Builder::new()
            .name("eden-prefetch-drain".to_owned())
            .spawn_scoped(scope, move || collect(&rx, &collector, requested));

        match draining {
            Err(error) => {
                // An environment failure, not a data one -- the same policy
                // `IoPool::new` applies to a worker that will not start.
                // Marking the batch finished is what turns every ask into a
                // miss, so the consumer runs at the old speed instead of
                // waiting for a thread that does not exist.
                tracing::warn!(source = NAME, error = %error,
                    "prefetch drain thread failed to start; fetches go to the inner source");
                drop(tx);
                lock(&shared.landing).finished = true;
            }
            Ok(_drain) => {
                let issuer = Arc::clone(&shared);
                if let Err(error) = std::thread::Builder::new()
                    .name("eden-prefetch".to_owned())
                    .spawn_scoped(scope, move || issue(inner, batch, tx, &issuer))
                {
                    // The sender went with the closure that did not start, so
                    // the drain thread ends and closes the batch on its own.
                    tracing::warn!(source = NAME, error = %error,
                        "prefetch issuing thread failed to start; fetches go to the inner source");
                }
            }
        }

        // Dropped at the end of this block, which is what cancels the issuer
        // before the scope joins it -- on the unwinding path too.
        let source = PrefetchSource {
            inner,
            shared: Arc::clone(&shared),
        };
        work(&source)
    })
}

/// Issues the batch and hands its completions to the drain.
///
/// Owns the sender, so **dropping the inner source's future is what ends the
/// drain**: there is no other close signal and there does not need to be.
fn issue(
    inner: &dyn AssetSource,
    ids: Vec<AssetId>,
    out: SyncSender<Completion>,
    shared: &Arc<Shared>,
) {
    let mut fetching = inner.fetch_many(ids, out);
    block_on(std::future::poll_fn(|cx| {
        // Stored BEFORE the check: a `drop` that set `cancelled` after the
        // check takes this waker under the same lock and wakes it.
        *lock(&shared.driver) = Some(cx.waker().clone());
        if shared.cancelled.load(Ordering::Acquire) {
            return Poll::Ready(());
        }
        fetching.as_mut().poll(cx)
    }));
    drop(fetching);
}

/// Records every completion as it arrives, then closes the batch.
///
/// Ends when the issuer drops the sender, which happens whether the batch
/// finished, was cancelled, or never started.
fn collect(rx: &Receiver<Completion>, shared: &Arc<Shared>, requested: usize) {
    let mut counts = Counts::default();
    while let Ok(completion) = rx.recv() {
        deposit(shared, completion, &mut counts);
    }
    finish(shared);

    tracing::debug!(
        source = NAME,
        requested,
        ready = counts.ready,
        failed = counts.failed,
        foreign = counts.foreign,
        cancelled = shared.cancelled.load(Ordering::Acquire),
        "prefetch batch finished"
    );
}

/// Records one completion and hands it to anyone already waiting.
fn deposit(shared: &Arc<Shared>, completion: Completion, counts: &mut Counts) {
    let mut deliveries: Vec<(OneshotSend<Delivery>, Delivery)> = Vec::new();
    {
        let mut landing = lock(&shared.landing);
        if !landing.wanted.contains(&completion.id) {
            // Never stored. This is the whole memory bound: the map cannot
            // grow past the warm list however the inner source behaves.
            counts.foreign = counts.foreign.saturating_add(1);
            return;
        }
        let waiters = landing.waiters.remove(&completion.id).unwrap_or_default();
        match completion.result {
            Ok(asset) => {
                counts.ready = counts.ready.saturating_add(1);
                for waiter in waiters {
                    deliveries.push((waiter, Some(Ok(asset.clone()))));
                }
                landing.ready.insert(completion.id, Landed::Ready(asset));
            }
            Err(error) => {
                counts.failed = counts.failed.saturating_add(1);
                let mut waiters = waiters.into_iter();
                match waiters.next() {
                    // The first waiter gets the real error. `StoreError` is
                    // not `Clone`, so everyone behind it is sent to the inner
                    // source, which will produce its own.
                    // Served now, so no longer this batch's to wait on: see
                    // `claim`'s `Failed` arm.
                    Some(first) => {
                        landing.wanted.remove(&completion.id);
                        deliveries.push((first, Some(Err(error))));
                        for waiter in waiters {
                            deliveries.push((waiter, None));
                        }
                    }
                    None => {
                        landing.ready.insert(completion.id, Landed::Failed(error));
                    }
                }
            }
        }
    }
    // Outside the lock: a send may poll the waiting future on this thread,
    // which would re-enter `claim` and deadlock.
    for (sender, value) in deliveries {
        sender.send(value);
    }
}

/// Closes the batch: nothing more will land, so nobody may wait on it.
fn finish(shared: &Arc<Shared>) {
    let abandoned: Vec<OneshotSend<Delivery>> = {
        let mut landing = lock(&shared.landing);
        landing.finished = true;
        landing.waiters.drain().flat_map(|(_, w)| w).collect()
    };
    for sender in abandoned {
        sender.send(None);
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
