//! A persistent pool of worker threads for the frame's pure
//! prepare work (the instanced parts' lists, `Scene::sorted_groups`).
//!
//! [`RenderWorkers::map`] runs a closure over a slice on the workers and the
//! calling thread together and returns the results in item order, so a job's
//! output does not depend on which thread ran it. The pool records no command
//! and touches no Vulkan object. Three threads, or fewer on a machine with
//! under 6 logical cores (none: everything on the calling thread).
//!
//! Eden-original plumbing.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;

/// The pool's threads.
const DEFAULT_WORKERS: usize = 3;
/// Logical cores left to the frame thread, the pipeline builder and the
/// audio and network threads when the default is used.
const RESERVED_CORES: usize = 3;

type Job = Box<dyn FnOnce() + Send + 'static>;

/// How many sent jobs have not finished.
#[derive(Debug)]
struct Outstanding {
    left: Mutex<usize>,
    zero: Condvar,
}

impl Outstanding {
    fn finish_one(&self) {
        let mut left = self.left.lock().unwrap_or_else(PoisonError::into_inner);
        *left = left.saturating_sub(1);
        if *left == 0 {
            self.zero.notify_all();
        }
    }

    fn wait(&self) {
        let mut left = self.left.lock().unwrap_or_else(PoisonError::into_inner);
        while *left > 0 {
            left = self.zero.wait(left).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// Counts its job finished when dropped: run, panicked, or never delivered.
struct Finish(Arc<Outstanding>);

impl Drop for Finish {
    fn drop(&mut self) {
        self.0.finish_one();
    }
}

/// Blocks until every job has finished when dropped, on every path out of
/// [`RenderWorkers::map`].
struct WaitAll<'a>(&'a Outstanding);

impl Drop for WaitAll<'_> {
    fn drop(&mut self) {
        self.0.wait();
    }
}

/// The frame's pool for work outside this crate (agent
/// posing): `f` over `0..count`, on the workers and the calling thread.
#[derive(Debug, Clone, Copy)]
pub struct Workers<'a>(pub(crate) &'a RenderWorkers);

impl Workers<'_> {
    /// `work(at)` once for every `at` in `0..count`, on any threads; returns
    /// when every call has finished. A panic resumes here.
    pub fn for_each(&self, count: usize, work: &(dyn Fn(usize) + Sync)) {
        let items: Vec<usize> = (0..count).collect();
        self.0.map(&items, |&at| work(at));
    }
}

/// The pool.
#[derive(Debug)]
pub(crate) struct RenderWorkers {
    queues: Vec<Sender<Job>>,
    threads: Vec<JoinHandle<()>>,
}

impl RenderWorkers {
    /// The pool: [`DEFAULT_WORKERS`] threads, fewer on a machine with under
    /// 6 logical cores; `None` for 0 or when no thread could be started.
    pub(crate) fn for_machine() -> Option<Self> {
        let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        Self::with_threads(DEFAULT_WORKERS.min(cores.saturating_sub(RESERVED_CORES)))
    }

    /// A pool of `count` threads; `None` for 0 or when none could be started.
    fn with_threads(count: usize) -> Option<Self> {
        let mut queues = Vec::with_capacity(count);
        let mut threads = Vec::with_capacity(count);
        for index in 0..count {
            let (queue, jobs) = channel::<Job>();
            let spawned = std::thread::Builder::new()
                .name(format!("eden-render-worker-{index}"))
                .spawn(move || {
                    crate::profile::thread_name(&format!("eden-render-worker-{index}"));
                    while let Ok(job) = jobs.recv() {
                        job();
                    }
                });
            match spawned {
                Ok(thread) => {
                    queues.push(queue);
                    threads.push(thread);
                }
                Err(error) => {
                    tracing::warn!(%error, index, "could not start a render worker");
                    break;
                }
            }
        }
        if queues.is_empty() {
            None
        } else {
            Some(Self { queues, threads })
        }
    }

    /// `f` over `items`, on the workers and this thread, the results in item
    /// order. A panic in `f` resumes here once every job has finished.
    pub(crate) fn map<T: Sync, R: Send>(&self, items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
        let next = AtomicUsize::new(0);
        let work = |out: &Sender<(usize, std::thread::Result<R>)>| {
            loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some(item) = items.get(at) else {
                    break;
                };
                let outcome = catch_unwind(AssertUnwindSafe(|| f(item)));
                if out.send((at, outcome)).is_err() {
                    break;
                }
            }
        };
        let (results, collected) = channel();
        let outstanding = Arc::new(Outstanding {
            left: Mutex::new(self.queues.len()),
            zero: Condvar::new(),
        });
        {
            // Dropped before everything the jobs borrow.
            let _all = WaitAll(&outstanding);
            for queue in &self.queues {
                let finish = Finish(Arc::clone(&outstanding));
                let out = results.clone();
                let work = &work;
                let job: Box<dyn FnOnce() + Send + '_> = Box::new(move || {
                    let _finish = finish;
                    work(&out);
                    drop(out);
                });
                // SAFETY: only the lifetime changes. The job borrows `work`
                // (and through it `items`, `next` and `f`), all of which
                // outlive `_all` above; `_all`'s drop blocks until this job
                // has dropped its `Finish`, which it does after its last use
                // of them, on every path: run, unwound (`f` is also caught),
                // or undelivered (`send` returns the job and it drops here).
                let job: Job =
                    unsafe { std::mem::transmute::<Box<dyn FnOnce() + Send + '_>, Job>(job) };
                drop(queue.send(job));
            }
            work(&results);
        }
        drop(results);
        let mut slots: Vec<Option<R>> = items.iter().map(|_| None).collect();
        let mut panicked = None;
        for (at, outcome) in collected.try_iter() {
            match outcome {
                Ok(value) => {
                    if let Some(slot) = slots.get_mut(at) {
                        *slot = Some(value);
                    }
                }
                Err(payload) => panicked = Some(payload),
            }
        }
        if let Some(payload) = panicked {
            resume_unwind(payload);
        }
        items
            .iter()
            .zip(slots)
            .map(|(item, slot)| slot.unwrap_or_else(|| f(item)))
            .collect()
    }
}

impl Drop for RenderWorkers {
    fn drop(&mut self) {
        self.queues.clear();
        for thread in self.threads.drain(..) {
            drop(thread.join());
        }
    }
}

/// `f` over `items` on `workers`, or here without them.
pub(crate) fn map_on<T: Sync, R: Send>(
    workers: Option<&RenderWorkers>,
    items: &[T],
    f: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    match workers {
        Some(workers) if items.len() > 1 => workers.map(items, f),
        _ => items.iter().map(f).collect(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, reason = "test fixture")]

    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::{RenderWorkers, map_on};

    /// The results come back in item order from borrowed data, whichever
    /// thread ran each, and every item runs exactly once. **Fails if** a
    /// result is keyed by arrival or an item is skipped or repeated.
    #[test]
    fn results_are_in_item_order_and_each_item_runs_once() {
        let pool = RenderWorkers::with_threads(3).expect("a pool");
        let items: Vec<usize> = (0..1000).collect();
        let runs = AtomicUsize::new(0);
        let doubled = pool.map(&items, |&v| {
            runs.fetch_add(1, Ordering::Relaxed);
            v * 2
        });
        assert_eq!(doubled, items.iter().map(|v| v * 2).collect::<Vec<_>>());
        assert_eq!(runs.load(Ordering::Relaxed), items.len());
        assert_eq!(map_on(None, &items, |&v| v + 1)[10], 11);
        let empty: [usize; 0] = [];
        assert_eq!(pool.map(&empty, |&v| v), Vec::<usize>::new());
    }

    /// A panic in the closure reaches the caller only after every job has
    /// finished, and the pool still works. **Fails if** `map` returns while a
    /// job can still touch the caller's stack.
    #[test]
    fn a_panic_reaches_the_caller_and_the_pool_survives() {
        let pool = RenderWorkers::with_threads(3).expect("a pool");
        let items: Vec<usize> = (0..64).collect();
        let finished = AtomicUsize::new(0);
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            pool.map(&items, |&v| {
                assert!(v != 7, "item seven");
                finished.fetch_add(1, Ordering::Relaxed);
            })
        }));
        assert!(outcome.is_err());
        assert_eq!(finished.load(Ordering::Relaxed), items.len() - 1);
        assert_eq!(pool.map(&[1_usize, 2], |&v| v), vec![1, 2]);
    }
}
