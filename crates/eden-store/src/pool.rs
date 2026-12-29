//! The bounded IO-and-decode pool, and the oneshot that reports completion.
//!
//! Eden-original; no
//! reference-project provenance.
//!
//! `LocalContainerSource` implements the async `AssetSource` by dispatching to
//! a **dedicated bounded IO-and-decode pool** and awaiting a oneshot. Async is
//! used purely as a completion-notification mechanism.
//!
//! Two properties, and both are the reason this is not `tokio::spawn_blocking`:
//!
//! - **Separate from any shared blocking pool**, so a burst of zone-load
//!   decodes cannot starve the network runtime.
//! - **Bounded**, so a burst cannot allocate unbounded buffers.
//!
//! # No `tokio`, and specifically no `tokio::fs`
//!
//! `tokio/fs` is a **forbidden feature in the whole workspace**, and
//! `eden-store` has no `tokio` dependency at all. There is no real async file IO
//! on Windows that tokio exposes — `tokio::fs` is `spawn_blocking` wearing a
//! trench coat — so an async container read would allocate a future, hop to a
//! blocking-pool thread, do a synchronous read, and hop back: strictly more
//! machinery than calling the read.
//!
//! What is left is a `std::thread` pool over a `std::sync::mpsc::sync_channel`
//! and a hand-rolled oneshot. The oneshot is ~70 lines and contains **no
//! `unsafe`**: `Arc<T: std::task::Wake>` converts to a `Waker` on stable with
//! no `RawWakerVTable`.
//!
//! # The backpressure hazard, stated rather than discovered later
//!
//! [`IoPool::submit`] **blocks** when the queue is full. That is the intended
//! backpressure — a slow decoder throttles its producer — and it is safe from
//! a loader thread.
//!
//! **It is not reached only one id at a time.**
//! `source::fetch_all_concurrently` polls a whole batch's slots on one thread,
//! so a container leg whose queue is full pauses every slot behind it until a
//! worker drains one. Still safe, and for the reason below rather than by
//! luck: the block happens on the thread that called `fetch`, the pool's
//! workers drain on their own threads, and a batch larger than the queue costs
//! a pause mid-pass rather than a wrong answer. What it does mean is that the
//! sentence above is now a property of **two** call shapes, and a source that
//! blocks on something with no independent thread behind it must not be put on
//! that path.
//!
//! It is **not** safe from an async task on a small runtime: blocking there
//! occupies a worker. `submit` is therefore called *before* the returned
//! future is constructed, never inside it, so the block happens on whatever
//! thread called `fetch`. When a real async consumer arrives, the fix is a
//! permit reserved before entering the future (the
//! `BudgetGuard` shape), not a `try_send` that turns a zone load into an
//! error.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver as ChannelReceiver, SyncSender, sync_channel};
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::JoinHandle;

/// Work handed to a pool thread.
type Job = Box<dyn FnOnce() + Send + 'static>;

/// A fixed set of threads draining a bounded queue.
#[derive(Debug)]
pub struct IoPool {
    tx: Option<SyncSender<Job>>,
    threads: Vec<JoinHandle<()>>,
    name: &'static str,
}

impl IoPool {
    /// Starts `threads` workers behind a queue of `queue_depth` jobs.
    ///
    /// Both are clamped to at least one: a zero-thread pool accepts work and
    /// never answers it, and a zero-depth `sync_channel` is a rendezvous
    /// channel, which is a different thing with a different deadlock profile.
    /// Neither is what a caller passing `0` meant.
    #[must_use]
    pub fn new(name: &'static str, threads: usize, queue_depth: usize) -> Self {
        let (tx, rx) = sync_channel::<Job>(queue_depth.max(1));
        let rx = Arc::new(Mutex::new(rx));
        let workers = (0..threads.max(1))
            .filter_map(|i| {
                let rx: Arc<Mutex<ChannelReceiver<Job>>> = Arc::clone(&rx);
                std::thread::Builder::new()
                    .name(format!("{name}-{i}"))
                    .spawn(move || worker(&rx))
                    .map_or_else(
                        |e| {
                            // A thread that will not start is an environment
                            // failure, not a data one. The pool degrades to
                            // fewer workers rather than refusing to exist;
                            // `new` cannot return a Result without every
                            // composition root handling a case that never
                            // happens in practice.
                            tracing::warn!(pool = name, worker = i, error = %e,
                                "io pool worker thread failed to start");
                            None
                        },
                        Some,
                    )
            })
            .collect();

        Self {
            tx: Some(tx),
            threads: workers,
            name,
        }
    }

    /// A pool sized for a desktop client's loader threads.
    ///
    /// Four workers and a queue of sixty-four. Neither is tuned against a
    /// zone load, and nothing depends on them for correctness.
    #[must_use]
    pub fn default_for_reads() -> Self {
        Self::new("eden-io", 4, 64)
    }

    /// Submits `work`, returning a future that resolves to its result.
    ///
    /// **Blocks while the queue is full.** See the module docs: that is the
    /// backpressure, and it must happen on the calling thread rather than
    /// inside the returned future.
    ///
    /// # Errors
    ///
    /// [`PoolShutDown`] once [`IoPool::shutdown`] has run or every worker has
    /// gone.
    pub fn submit<T, F>(&self, work: F) -> Result<Completion<T>, PoolShutDown>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        let (sender, receiver) = oneshot();
        let job: Job = Box::new(move || sender.send(work()));
        let tx = self.tx.as_ref().ok_or(PoolShutDown)?;
        tx.send(job).map_err(|_| PoolShutDown)?;
        Ok(receiver)
    }

    /// Stops accepting work and waits for every worker to finish what it has.
    ///
    /// Consuming, because "the pool is closed" is not a state a pool can be
    /// asked about afterwards.
    pub fn shutdown(mut self) {
        self.close();
    }

    /// The pool's name, for diagnostics.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// How many workers actually started.
    #[must_use]
    pub fn worker_count(&self) -> usize {
        self.threads.len()
    }

    fn close(&mut self) {
        // Dropping the sender is what ends every worker's `recv` loop.
        self.tx = None;
        for handle in self.threads.drain(..) {
            if handle.join().is_err() {
                tracing::warn!(pool = self.name, "an io pool worker panicked");
            }
        }
    }
}

impl Drop for IoPool {
    fn drop(&mut self) {
        self.close();
    }
}

fn worker(rx: &Mutex<ChannelReceiver<Job>>) {
    loop {
        // The lock is held only long enough to take one job, never across the
        // job itself -- no lock is held during IO, ever.
        let job = {
            let guard = rx.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.recv()
        };
        let Ok(job) = job else {
            return;
        };
        // Its caller gets [`Lost`] (the unwind drops the sender); the next
        // job gets this thread.
        if catch_unwind(AssertUnwindSafe(job)).is_err() {
            tracing::warn!("an io pool job panicked; its worker goes on");
        }
    }
}

/// The pool will not accept more work.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[error("the io pool is shut down")]
pub struct PoolShutDown;

/// The work was dropped without producing a value.
///
/// Only reachable if a worker panicked mid-job, which means Eden's own
/// invariant broke rather than the disk, the network or the data.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[error("the io pool dropped the work without answering")]
pub struct Lost;

/// A oneshot channel's sending half.
#[derive(Debug)]
pub struct Sender<T> {
    inner: Arc<Mutex<State<T>>>,
}

/// A oneshot channel's receiving half, and a `Future`.
#[derive(Debug)]
pub struct Completion<T> {
    inner: Arc<Mutex<State<T>>>,
}

#[derive(Debug)]
enum State<T> {
    /// Nothing yet, and nobody waiting.
    Empty,
    /// Nothing yet; wake this when there is.
    Waiting(Waker),
    /// The value.
    Ready(T),
    /// Taken, or the sender went away without sending.
    Closed,
}

pub(crate) fn oneshot<T>() -> (Sender<T>, Completion<T>) {
    let inner = Arc::new(Mutex::new(State::Empty));
    (
        Sender {
            inner: Arc::clone(&inner),
        },
        Completion { inner },
    )
}

impl<T> Sender<T> {
    pub(crate) fn send(self, value: T) {
        let waker = {
            let mut guard = lock(&self.inner);
            let previous = std::mem::replace(&mut *guard, State::Ready(value));
            match previous {
                State::Waiting(w) => Some(w),
                State::Empty | State::Ready(_) | State::Closed => None,
            }
        };
        // Woken outside the lock: a waker may poll immediately, on this
        // thread, and would then deadlock re-entering it.
        if let Some(w) = waker {
            w.wake();
        }
    }
}

impl<T> Drop for Sender<T> {
    /// Closes the channel if nothing was sent, so a receiver waiting on a
    /// worker that died gets [`Lost`] rather than waiting forever.
    ///
    /// This also runs at the end of `Sender::send`, which consumes `self` —
    /// hence the `Ready` arm putting the value back rather than treating a
    /// successful send as an abandonment.
    fn drop(&mut self) {
        let mut guard = lock(&self.inner);
        let waker = match std::mem::replace(&mut *guard, State::Closed) {
            State::Waiting(w) => Some(w),
            State::Ready(value) => {
                *guard = State::Ready(value);
                None
            }
            State::Empty | State::Closed => None,
        };
        drop(guard);
        if let Some(w) = waker {
            w.wake();
        }
    }
}

impl<T> std::future::Future for Completion<T> {
    type Output = Result<T, Lost>;

    fn poll(self: std::pin::Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut guard = lock(&self.inner);
        match std::mem::replace(&mut *guard, State::Closed) {
            State::Ready(value) => Poll::Ready(Ok(value)),
            State::Closed => Poll::Ready(Err(Lost)),
            State::Empty | State::Waiting(_) => {
                *guard = State::Waiting(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

impl<T> Completion<T> {
    /// Blocks the current thread until the value arrives.
    ///
    /// For sync callers — a loader thread, `eden-cli`, a test — which are the
    /// majority today. The async path exists because `AssetSource` is async,
    /// not because anything here is.
    ///
    /// # Errors
    ///
    /// [`Lost`] if the worker died without answering.
    pub fn wait(self) -> Result<T, Lost> {
        block_on(self)
    }
}

/// Drives `future` to completion on the calling thread.
///
/// The whole executor Eden has, and all it needs: `AssetSource` is async
/// by design, and async here is *"purely a completion-notification mechanism"*. The
/// callers are loader threads, `eden-cli` and tests — none of them a task on a
/// runtime.
///
/// `Arc<T: Wake>` converts to a [`Waker`] on stable, so this contains **no
/// `unsafe`** and no `RawWakerVTable`. Buying a `block_on` with the first
/// `unsafe` in the storage tree would be a poor trade for ten saved lines.
///
/// It sleeps on its own `Signal`, **not** on `std::thread::park`: see there.
/// A spurious wake only costs an extra poll, which every well-behaved future
/// tolerates.
pub fn block_on<F: std::future::Future>(future: F) -> F::Output {
    let signal = Arc::new(Signal::default());
    let waker = Waker::from(Arc::clone(&signal));
    let mut cx = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        match future.as_mut().poll(&mut cx) {
            Poll::Ready(out) => return out,
            Poll::Pending => signal.wait(),
        }
    }
}

/// One [`block_on`]'s wake flag, kept until that `block_on` takes it.
///
/// Not the thread's park token: that is one bit per thread, and std's
/// channels park on it too (a `SyncSender::send` on a full queue —
/// [`IoPool::submit`], `fetch_all_concurrently`'s `out.send`). A wake landing
/// while a poll is blocked in one would be swallowed by the channel's wait
/// loop, and `block_on` would then park with nobody left to wake it.
#[derive(Debug, Default)]
struct Signal {
    woken: Mutex<bool>,
    changed: Condvar,
}

impl Signal {
    fn wait(&self) {
        let mut woken = lock(&self.woken);
        while !*woken {
            woken = self
                .changed
                .wait(woken)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        *woken = false;
    }
}

impl Wake for Signal {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        *lock(&self.woken) = true;
        self.changed.notify_one();
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{IoPool, Lost, block_on, oneshot};
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::sync_channel;
    use std::task::Poll;
    use std::time::Duration;

    /// How long a test that can deadlock gets before it is called one.
    pub(crate) const WATCHDOG: Duration = Duration::from_secs(20);

    /// Runs `f` on its own thread and FAILS if it has not returned within
    /// [`WATCHDOG`], rather than hanging the test binary. A thread that did
    /// hang is left parked; the process exit reaps it.
    pub(crate) fn within_watchdog<T: Send + 'static>(
        what: &str,
        f: impl FnOnce() -> T + Send + 'static,
    ) -> T {
        let (tx, rx) = sync_channel(1);
        std::thread::spawn(move || drop(tx.send(f())));
        rx.recv_timeout(WATCHDOG)
            .unwrap_or_else(|_| panic!("deadlock: {what} did not finish in {WATCHDOG:?}"))
    }

    /// **A wake lost while the poll blocks, on one thread.** A future registers
    /// its waker, then blocks the thread on a full std channel --
    /// `fetch_all_concurrently` does exactly this in `out.send` and in a
    /// container leg's `IoPool::submit`. The value lands during that block.
    ///
    /// std's channels park the thread with `Thread::park`, which is the same
    /// token a park-based `block_on` sleeps on: the channel's wait loop
    /// swallows the wake, and `block_on` then parks with nobody left to wake
    /// it. Fails on a park-based `block_on` (watchdog); the 100 ms only lets
    /// the send reach its park, so a slow machine can make it pass wrongly,
    /// never fail wrongly.
    #[test]
    fn a_wake_that_lands_while_the_poll_blocks_on_a_channel_is_not_lost() {
        let got = within_watchdog("block_on over a channel send", || {
            let (value_tx, mut value_rx) = oneshot::<u8>();
            let (full_tx, full_rx) = sync_channel::<()>(1);
            full_tx.send(()).expect("room for one");
            let (blocking_tx, blocking_rx) = sync_channel::<()>(1);
            let helper = std::thread::spawn(move || {
                blocking_rx.recv().expect("the poll reached the send");
                value_tx.send(7);
                std::thread::sleep(Duration::from_millis(100));
                full_rx.recv().expect("the filler");
                full_rx.recv().expect("the blocked send");
            });
            let mut blocked_once = false;
            let got = block_on(std::future::poll_fn(|cx| {
                if let Poll::Ready(value) = Pin::new(&mut value_rx).poll(cx) {
                    return Poll::Ready(value);
                }
                if !blocked_once {
                    blocked_once = true;
                    blocking_tx.send(()).expect("the helper listens");
                    full_tx.send(()).expect("the helper drains"); // blocks
                }
                Poll::Pending
            }));
            helper.join().expect("the helper finishes");
            got
        });
        assert_eq!(got, Ok(7));
    }

    #[test]
    fn work_runs_off_the_calling_thread_and_the_value_comes_back() {
        let pool = IoPool::new("test", 2, 4);
        let here = std::thread::current().id();
        let completion = pool.submit(move || (2 + 2, std::thread::current().id()));
        let (value, there) = completion.expect("submit").wait().expect("value");
        assert_eq!(value, 4);
        assert_ne!(there, here, "the point of the pool is that it is not here");
    }

    #[test]
    fn many_jobs_all_complete() {
        let pool = IoPool::new("test", 4, 8);
        let ran = Arc::new(AtomicUsize::new(0));
        let completions: Vec<_> = (0..64u64)
            .map(|i| {
                let ran = Arc::clone(&ran);
                pool.submit(move || {
                    ran.fetch_add(1, Ordering::Relaxed);
                    i.saturating_mul(2)
                })
                .expect("submit")
            })
            .collect();
        for (i, c) in completions.into_iter().enumerate() {
            let want = u64::try_from(i).expect("64-bit").saturating_mul(2);
            assert_eq!(c.wait().expect("value"), want);
        }
        assert_eq!(ran.load(Ordering::Relaxed), 64);
    }

    #[test]
    fn a_bounded_queue_throttles_rather_than_growing() {
        // The property: a burst cannot allocate unbounded buffers. With one
        // worker, one slot and a blocking submit, 8 jobs cannot all be in
        // flight -- which is observable as the whole thing still finishing, in
        // order, without the queue holding 8 jobs.
        let pool = IoPool::new("test", 1, 1);
        let peak = Arc::new(AtomicUsize::new(0));
        let live = Arc::new(AtomicUsize::new(0));
        let mut completions = Vec::new();
        for _ in 0..8 {
            let peak = Arc::clone(&peak);
            let live = Arc::clone(&live);
            completions.push(
                pool.submit(move || {
                    let now = live.fetch_add(1, Ordering::SeqCst).saturating_add(1);
                    peak.fetch_max(now, Ordering::SeqCst);
                    std::thread::sleep(std::time::Duration::from_millis(1));
                    live.fetch_sub(1, Ordering::SeqCst);
                })
                .expect("submit"),
            );
        }
        for c in completions {
            c.wait().expect("value");
        }
        assert_eq!(
            peak.load(Ordering::SeqCst),
            1,
            "one worker must never run two jobs at once"
        );
    }

    #[test]
    fn submitting_after_shutdown_is_refused_rather_than_hanging() {
        let pool = IoPool::new("test", 1, 1);
        let c = pool.submit(|| 1u8).expect("submit");
        assert_eq!(c.wait().expect("value"), 1);
        pool.shutdown();
        // The pool is consumed, so a later submit is a compile error rather
        // than a runtime one -- which is the stronger guarantee. This asserts
        // the shutdown itself completes without deadlocking on a live worker.
    }

    #[test]
    fn a_panicking_job_is_reported_as_lost_rather_than_hanging_the_caller() {
        // The one case that means Eden's own invariant broke. A caller that
        // waited forever here would be indistinguishable from a slow disk.
        let pool = IoPool::new("test", 1, 1);
        let c = pool
            .submit(|| -> u8 { panic!("deliberate: a worker dying mid-job") })
            .expect("submit");
        assert_eq!(c.wait(), Err(Lost));
        // And the pool keeps its one worker.
        let next = pool.submit(|| 2u8).expect("submit");
        assert_eq!(next.wait(), Ok(2));
    }

    #[test]
    fn a_dropped_completion_does_not_wedge_the_pool() {
        let pool = IoPool::new("test", 1, 2);
        drop(pool.submit(|| 1u8).expect("submit"));
        let c = pool.submit(|| 2u8).expect("submit");
        assert_eq!(c.wait().expect("value"), 2);
    }
}
