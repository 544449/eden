//! The two traits: where assets come from, and where they go.
//!
//! The network↔storage edge: provisioning lives behind `AssetSource` in
//! `eden-store`. Eden-original; no reference-project provenance.
//!
//! # Two traits, not one
//!
//! **No `put` on `AssetSource`.** Writing is a different
//! capability with a different concurrency model — many lock-free readers
//! against exactly one writer — and merging them would make a network source
//! implement a method it must reject at runtime.
//!
//! The other half of the same point: **persisting a download into the container is
//! not caching.** It is the authoritative write path, its failures are worth
//! surfacing, and its contents are never evicted. Naming it a cache invites the
//! next contributor to make it lossy and evictable, at which point a successfully
//! downloaded asset can silently vanish.
//!
//! # Why `async` here at all
//!
//! Async is purely a completion-notification mechanism. Eden is **not an async
//! application**; it is an application with an async network subsystem. Nothing
//! in this crate takes a runtime, `eden-store` has no `tokio` dependency, and
//! [`BoxFuture`] is `std::future::Future` in a `Box` — any executor drives it,
//! including [`crate::pool::Completion::wait`], which is a `park`/`unpark` loop
//! and the only driver Eden has today.

use crate::asset::{Asset, Completion, FetchRequest, Presence, RequestId};
use crate::error::StoreError;
use eden_core::AssetId;
use std::collections::VecDeque;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};

/// A boxed future.
///
/// `std::future::Future`, so this needs no `futures` crate and no runtime.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A place assets can come from.
///
/// # Cancellation contract
///
/// Dropping the future returned by [`Self::fetch`] must leave the source in a
/// state **indistinguishable from the fetch never having been requested**. In
/// particular a source that persists what it fetches must commit atomically or
/// not at all: a half-written container entry after a dropped future is a bug,
/// not a tolerable outcome.
///
/// The container satisfies this by construction rather than by unwinding
/// logic: a dropped fetch leaves at worst unreferenced bytes past the
/// committed high-water mark, and recovery
/// truncates them at the next open.
///
/// # Concurrency contract
///
/// [`Self::fetch`] takes `&self` and must be safe to call concurrently from
/// many tasks and many threads. Sources wrapping a single upstream connection
/// serialise internally; they do not push that onto callers.
///
/// # Integrity contract — read this before trusting a returned [`Asset`]
///
/// `Ok(Asset)` means the bytes are **self-consistent**. It does not mean they
/// are **authentic**, and for network-provisioned assets it cannot.
///
/// The only integrity check the game's file protocol offers is a CRC32 that
/// **the same peer** supplied alongside the bytes, in the same transfer. It
/// detects corruption in transit. A hostile or MITM-ed file server supplies
/// both halves and passes trivially. Nothing in the protocol authenticates
/// asset content.
///
/// Two consequences callers must not get wrong:
///
/// - Every returned payload is still **untrusted input**, parsed under the
///   bounded-cursor discipline, exactly like a byte read off a disk Eden does
///   not control. A successful fetch is not a reason to relax a bound.
/// - [`Asset::verification`] says which kind of check was actually performed.
///   Anything user-facing that says "verified" must consult it.
pub trait AssetSource: Send + Sync + fmt::Debug {
    /// Stable short name, for diagnostics and for fallthrough logging.
    ///
    /// `&'static str` rather than `&str`: it is used as a `tracing` field
    /// value and as a [`StoreError`] discriminant, both of which want a
    /// static.
    fn name(&self) -> &'static str;

    /// Fetches one asset's decompressed payload.
    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>>;

    /// Fetches stream `stream` of file `id`, decompressed, from a source that
    /// keeps a file's numbered streams (an archive chain: stream 0 a model's
    /// download form, 11 its collision component `0xB`).
    ///
    /// The default answers [`StoreError::NotFound`], so a composing source
    /// falls through and a caller can take another route: a container or the
    /// file service keeps one payload per id, not its streams. The payload is
    /// untrusted input like any other.
    fn fetch_stream(&self, id: AssetId, stream: u16) -> BoxFuture<'_, Result<Asset, StoreError>> {
        let _ = stream;
        ready(Err(StoreError::NotFound {
            id,
            origin: self.name(),
        }))
    }

    /// Cheap, non-authoritative presence check.
    ///
    /// **Must not perform IO that can block for more than microseconds and
    /// must not touch the network.** A container answers it from the in-memory
    /// index; a network source answers [`Presence::Unknown`] always.
    fn probe(&self, id: AssetId) -> Presence;

    /// Fetches many assets, delivering each completion as it lands.
    ///
    /// Completions arrive in **arbitrary order**. The call returns once every
    /// id has produced exactly one completion, or `out` has been dropped by
    /// the receiver — which is the batch's cancellation signal.
    ///
    /// `std::sync::mpsc::SyncSender`, not `tokio::sync::mpsc`: the consumer is
    /// a loader thread doing CPU-bound decode work, and a channel works from
    /// sync code, and makes progress a matter of counting, without a runtime. A
    /// bounded sender gives natural backpressure.
    fn fetch_many(&self, ids: Vec<AssetId>, out: SyncSender<Completion>) -> BoxFuture<'_, ()>;
}

/// A place assets can be durably kept.
///
/// Separate from [`AssetSource`]. Every method returns once the write
/// **is committed and would survive power loss** on Linux and Windows;
/// Eden makes no such claim on Darwin until the `F_FULLFSYNC` shim
/// lands, and that absence is stated rather than implied.
pub trait AssetStore: Send + Sync + fmt::Debug {
    /// Stable short name, for diagnostics.
    fn name(&self) -> &'static str;

    /// Durably records `bytes` under `id`, superseding any previous payload.
    fn put(&self, id: AssetId, bytes: Arc<[u8]>) -> BoxFuture<'_, Result<(), StoreError>>;
}

/// Implements [`AssetSource::fetch_many`] for a source whose only seam is
/// [`AssetSource::fetch`], by driving every fetch **at once**.
///
/// # Why this exists rather than a loop
///
/// `for id in ids { self.fetch(id).await }` satisfies the trait and destroys
/// the point of it: each id waits for the one before it, so a batch of N costs
/// N round trips. That was the defect fixed in [`crate::NetworkSource`] — which
/// could fix it by *enqueuing* every id before awaiting any, because it owns a
/// driver with an enqueue seam — and it survived one layer up, in
/// [`crate::CompositeSource`] and [`crate::WriteThroughSource`], which have no
/// such seam: a composite's `fetch` is a chain of `await`s by construction and
/// nothing happens until it is polled.
///
/// **So the shape here is to poll all N, not to enqueue all N.** Every future
/// is created, then every one is polled before any is awaited to completion.
/// Underneath, each reaches the network source's own `fetch`, whose `enqueue`
/// runs on the call — so by the end of the first pass every id is outstanding
/// on the one connection, which is what retail does.
///
/// # Cost
///
/// Each pending fetch gets **its own waker**, so a completion re-polls one
/// future rather than all of them. A single shared waker would have made a
/// batch quadratic in its own size, which is the kind of thing that is fine at
/// the 25 ids a chapter load asks for and not fine at the first caller who asks
/// for more.
///
/// Completions are sent as they resolve — *"arbitrary order"*, which the trait
/// permits — and `out` being dropped ends the batch, dropping every fetch still
/// in flight. That is the cancellation the trait already requires of `fetch`.
///
/// # What a blocking source does to a pass, since one is on this path
///
/// Every slot is polled on **one** thread, so a `fetch` that blocks rather
/// than returning `Pending` stalls the slots behind it for as long as it
/// blocks. That is reachable today and is not a defect: a chain's container
/// leg calls [`crate::IoPool::submit`], which blocks while its queue is full,
/// *deliberately*, as the backpressure a slow decoder applies to its producer.
/// It cannot deadlock — the pool's workers drain on their own threads — and it
/// costs a batch bigger than the queue a pause mid-pass rather than a wrong
/// answer. A source that blocks on something with **no independent thread
/// behind it** must not be put here; the ones in this crate do not.
pub(crate) fn fetch_all_concurrently<'a>(
    source: &'a (dyn AssetSource + 'a),
    ids: Vec<AssetId>,
    out: SyncSender<Completion>,
) -> BoxFuture<'a, ()> {
    Box::pin(async move {
        // Created first, polled second. A `None` slot is one that has already
        // answered.
        let mut slots: Vec<Option<Slot<'a>>> = ids
            .into_iter()
            .map(|id| {
                let req = FetchRequest::one_off(id);
                Some(Slot {
                    id,
                    request: req.request,
                    future: source.fetch(req),
                })
            })
            .collect();

        // Every slot starts queued for its first poll, which is what puts the
        // whole batch in flight before anything is awaited.
        let queue = Arc::new(ReadyQueue::with_all(slots.len()));
        let mut left = slots.len();

        std::future::poll_fn(move |cx| {
            queue.set_parent(cx.waker());
            while let Some(index) = queue.take() {
                let Some(slot) = slots.get_mut(index) else {
                    continue;
                };
                let Some(pending) = slot.as_mut() else {
                    continue; // already answered; a late wake is not an error
                };
                let waker = Waker::from(Arc::new(SlotWake {
                    index,
                    queue: Arc::clone(&queue),
                }));
                let mut slot_cx = Context::from_waker(&waker);
                let Poll::Ready(result) = pending.future.as_mut().poll(&mut slot_cx) else {
                    continue;
                };
                let completion = Completion {
                    id: pending.id,
                    request: pending.request,
                    result,
                };
                // Dropped before the send: the answer is out of the slot, and
                // nothing may poll a finished future again.
                *slot = None;
                left = left.saturating_sub(1);
                if out.send(completion).is_err() {
                    // The receiver dropped: the batch is cancelled, and
                    // returning here drops every fetch still in flight.
                    return Poll::Ready(());
                }
            }
            if left == 0 {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
    })
}

/// One id being fetched, and what to label its answer with.
struct Slot<'a> {
    id: AssetId,
    request: RequestId,
    future: BoxFuture<'a, Result<Asset, StoreError>>,
}

/// Which slots want polling, and who to wake when that changes.
#[derive(Debug, Default)]
struct ReadyQueue {
    woken: Mutex<VecDeque<usize>>,
    parent: Mutex<Option<Waker>>,
}

impl ReadyQueue {
    /// Every slot queued for its first poll.
    fn with_all(count: usize) -> Self {
        Self {
            woken: Mutex::new((0..count).collect()),
            parent: Mutex::new(None),
        }
    }

    fn take(&self) -> Option<usize> {
        lock(&self.woken).pop_front()
    }

    fn set_parent(&self, waker: &Waker) {
        *lock(&self.parent) = Some(waker.clone());
    }
}

/// The waker one slot is polled with.
struct SlotWake {
    index: usize,
    queue: Arc<ReadyQueue>,
}

impl Wake for SlotWake {
    fn wake(self: Arc<Self>) {
        lock(&self.queue.woken).push_back(self.index);
        // Taken, then woken **outside the lock**: an executor may poll
        // inline on `wake`, which would re-enter `set_parent` and deadlock.
        // The same reason `pool::Sender::send` wakes outside its own lock.
        // Losing the stored waker costs nothing -- the poll this wake causes
        // re-installs it, and a slot woken in the meantime is already queued.
        let parent = lock(&self.queue.parent).take();
        if let Some(parent) = parent {
            parent.wake();
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Wraps a ready value as a `BoxFuture`, for the error paths that resolve
/// without doing any work.
pub(crate) fn ready<T: Send + 'static>(value: T) -> BoxFuture<'static, T> {
    Box::pin(std::future::ready(value))
}
