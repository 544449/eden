//! The character workers: the threads that decode and build characters off
//! the frame, over one open archive.
//!
//! The caller owns the queue's order ([`Workers::edit`]): it puts what is
//! shown first at the front and takes out what is no longer wanted. The
//! workers take from the front, one job each, and answer in the order they
//! finish. Dropping [`Workers`] empties the queue, tells the jobs in hand to
//! stop and joins every thread, so no GPU work outlives the screen.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use eden_client::PregameLoader;

/// The most characters built at once. Measured on 14 cards, 16 threads: the
/// last after 1170 ms with one, 651 with two, 491 with four, 420 with eight.
const MOST: usize = 4;

/// How many characters to build at once here: half the processor's threads,
/// at most [`MOST`].
#[allow(clippy::integer_division, reason = "a whole number of threads")]
pub fn count() -> usize {
    std::thread::available_parallelism()
        .map_or(1, |n| n.get() / 2)
        .clamp(1, MOST)
}

/// Opens Eden's container first, `archive` behind it, either alone; no
/// network. `None`, logged, when there is neither or one will not open: every
/// character is the placeholder.
pub fn open(archive: Option<PathBuf>) -> impl Fn() -> Option<PregameLoader> {
    move || {
        PregameLoader::open_container_then_legacy(None, archive.as_deref())
            .inspect_err(|error| {
                tracing::warn!(%error, "no container and no archive, or one will not open; the characters show the placeholder");
            })
            .ok()
    }
}

/// What the threads share.
struct Shared<J> {
    queue: Mutex<VecDeque<J>>,
    /// Signalled when the queue or [`Self::stop`] changes.
    changed: Condvar,
    stop: AtomicBool,
}

impl<J> Shared<J> {
    fn queue(&self) -> MutexGuard<'_, VecDeque<J>> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The front job, waited for; `None` once told to stop.
    fn next(&self) -> Option<J> {
        let mut queue = self.queue();
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(job) = queue.pop_front() {
                return Some(job);
            }
            queue = self
                .changed
                .wait(queue)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Every thread ends at its next check; the queue is dropped.
    fn stop(&self) {
        let mut queue = self.queue();
        self.stop.store(true, Ordering::Relaxed);
        queue.clear();
        self.changed.notify_all();
    }
}

/// Ends every worker when one panics: its job is never answered, and the
/// caller hears that the workers ended instead of waiting for it.
struct EndAllOnPanic<'a, J>(&'a Shared<J>);

impl<J> Drop for EndAllOnPanic<'_, J> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.stop();
        }
    }
}

/// Threads that turn jobs `J` into answers `D` ([module docs](self)).
pub struct Workers<J, D> {
    name: &'static str,
    shared: Arc<Shared<J>>,
    done: Receiver<D>,
    threads: Vec<JoinHandle<()>>,
}

impl<J, D> std::fmt::Debug for Workers<J, D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Workers")
            .field("name", &self.name)
            .field("threads", &self.threads.len())
            .finish_non_exhaustive()
    }
}

impl<J: Send + 'static, D: Send + 'static> Workers<J, D> {
    /// Starts `threads` workers called `name`. The first job opens the
    /// archive with `open`, once for all of them. `build` answers a job;
    /// it is given the flag that tells it to stop early, and its `None` (it
    /// stopped) is not sent. `None`, logged, when no thread starts.
    pub fn start(
        name: &'static str,
        threads: usize,
        open: impl Fn() -> Option<PregameLoader> + Send + Sync + 'static,
        build: impl Fn(Option<&PregameLoader>, J, &AtomicBool) -> Option<D> + Send + Sync + 'static,
    ) -> Option<Self> {
        let shared = Arc::new(Shared {
            queue: Mutex::new(VecDeque::new()),
            changed: Condvar::new(),
            stop: AtomicBool::new(false),
        });
        let (send, done) = channel();
        let loader = OnceLock::new();
        let work = Arc::new(move |shared: &Shared<J>, send: &Sender<D>| {
            let _end = EndAllOnPanic(shared);
            while let Some(job) = shared.next() {
                let loader = loader.get_or_init(&open).as_ref();
                if let Some(answer) = build(loader, job, &shared.stop)
                    && send.send(answer).is_err()
                {
                    return;
                }
            }
        });
        let mut started = Vec::new();
        for _ in 0..threads.max(1) {
            let (work, shared, send) = (Arc::clone(&work), Arc::clone(&shared), send.clone());
            match std::thread::Builder::new()
                .name(name.to_owned())
                .spawn(move || work(&shared, &send))
            {
                Ok(thread) => started.push(thread),
                // The others do its share.
                Err(error) => tracing::warn!(%error, name, "a character worker will not start"),
            }
        }
        (!started.is_empty()).then_some(Self {
            name,
            shared,
            done,
            threads: started,
        })
    }

    /// Changes what waits, front first; a job in hand is not in it.
    pub fn edit<R>(&self, change: impl FnOnce(&mut VecDeque<J>) -> R) -> R {
        let changed = change(&mut self.shared.queue());
        self.shared.changed.notify_all();
        changed
    }

    /// The next answer: at once, or waited for as long as `wait`. An `Err`
    /// is none yet (`false`) or none ever, the workers ended (`true`).
    pub fn answer(&self, wait: Option<Duration>) -> Result<D, bool> {
        match wait {
            Some(wait) => self
                .done
                .recv_timeout(wait)
                .map_err(|e| matches!(e, RecvTimeoutError::Disconnected)),
            None => self
                .done
                .try_recv()
                .map_err(|e| matches!(e, TryRecvError::Disconnected)),
        }
    }
}

impl<J, D> Drop for Workers<J, D> {
    fn drop(&mut self) {
        self.shared.stop();
        for thread in self.threads.drain(..) {
            if thread.join().is_err() {
                tracing::warn!(name = self.name, "a character worker panicked");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    const WAIT: Option<Duration> = Some(Duration::from_secs(20));

    /// One worker takes the queue from the front as it stands: a job put at
    /// the front goes first, one taken out is never built, and the archive
    /// is opened once.
    #[test]
    fn the_queue_is_built_front_first_as_the_caller_left_it() {
        static OPENED: AtomicUsize = AtomicUsize::new(0);
        let (go, gate) = channel::<()>();
        let gate = Mutex::new(gate);
        let workers = Workers::start(
            "test",
            1,
            || {
                OPENED.fetch_add(1, Ordering::Relaxed);
                None
            },
            move |_, job: u32, _| {
                let _ = gate.lock().expect("the gate").recv();
                Some(job)
            },
        )
        .expect("a thread");
        workers.edit(|q| q.push_back(1));
        // Once the worker has job 1 in hand.
        while !workers.shared.queue().is_empty() {
            std::thread::yield_now();
        }
        workers.edit(|q| q.extend([2, 3, 4]));
        workers.edit(|q| {
            q.retain(|&job| job != 3);
            q.push_front(5);
        });
        drop(go);
        let built: Vec<u32> = (0..4)
            .map(|_| workers.answer(WAIT).expect("an answer"))
            .collect();
        assert_eq!(built, [1, 5, 2, 4]);
        assert_eq!(workers.answer(None), Err(false), "nothing more, not ended");
        assert_eq!(OPENED.load(Ordering::Relaxed), 1);
    }

    /// Several workers run at once: four jobs that each wait for all four
    /// are answered.
    #[test]
    fn the_workers_build_at_the_same_time() {
        let together = std::sync::Barrier::new(4);
        let workers = Workers::start(
            "test",
            4,
            || None,
            move |_, job: u32, _| {
                together.wait();
                Some(job)
            },
        )
        .expect("threads");
        workers.edit(|q| q.extend(0..4));
        let mut built: Vec<u32> = (0..4)
            .map(|_| workers.answer(WAIT).expect("an answer"))
            .collect();
        built.sort_unstable();
        assert_eq!(built, [0, 1, 2, 3]);
    }

    /// Dropped with a job in hand and more waiting: the job in hand is told
    /// to stop, the rest never start, and no thread is left.
    #[test]
    fn a_drop_stops_the_job_in_hand_and_joins() {
        let begun = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&begun);
        let workers = Workers::start(
            "test",
            1,
            || None,
            move |_, _job: u32, stop| {
                count.fetch_add(1, Ordering::Relaxed);
                while !stop.load(Ordering::Relaxed) {
                    std::thread::yield_now();
                }
                None::<u32>
            },
        )
        .expect("a thread");
        workers.edit(|q| q.extend([1, 2, 3]));
        while begun.load(Ordering::Relaxed) == 0 {
            std::thread::yield_now();
        }
        drop(workers);
        assert_eq!(begun.load(Ordering::Relaxed), 1, "the rest never started");
        assert_eq!(Arc::strong_count(&begun), 1, "every thread ended");
    }

    /// A job that panics ends the workers, so its caller is told instead of
    /// waiting for an answer that never comes.
    #[test]
    fn a_panic_ends_the_workers() {
        let workers = Workers::start(
            "test",
            3,
            || None,
            |_, job: u32, _| {
                assert_ne!(job, 1, "the panic this test asks for");
                Some(job)
            },
        )
        .expect("threads");
        workers.edit(|q| q.push_back(1));
        assert_eq!(workers.answer(WAIT), Err(true));
    }
}
