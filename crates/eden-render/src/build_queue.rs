//! The record-time pipeline builds' one bounded queue.
//!
//! A record that finds a pipeline missing skips its draw and queues the build
//! here (the mesh registry, the translated-shader draws, the lazy casters and
//! particles). A fixed set of workers, started once, takes the jobs in ask
//! order: builds a draw waits on first ([`Level::Waited`]), then the
//! speculative ones ([`Level::Spare`], the effect warms). One thread per
//! missing key, uncapped, once starved the frame thread and finished every
//! waiting draw near the end of the burst. Load-time builds keep their own
//! scoped threads and never come here, so a queued job may wait on one of
//! them (a registry slot a load is building) but never on another queued job.
//!
//! Eden-original.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// A build, run once on a worker.
pub(crate) type Job = Box<dyn FnOnce() + Send + 'static>;

/// A job's place in the queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// A draw is skipped until it is built: before every spare job.
    Waited,
    /// Speculative (an effect warm): after every waited job.
    Spare,
}

/// The most passes the load counters keep apart.
pub const PASSES: usize = 8;

/// One pass's record-time builds on the queue ([`crate::PipelineStats`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PassLoad {
    /// The pass (`""`: an unused row).
    pub pass: &'static str,
    /// The most of its builds that ran at once.
    pub peak: u32,
    /// Wall time with at least one of its builds running, milliseconds.
    pub busy_ms: f64,
}

/// How many workers: Eden's choice, the logical CPUs less two (the frame
/// thread and one for the rest), at least one.
pub(crate) fn worker_count() -> usize {
    std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .saturating_sub(2)
        .max(1)
}

/// One counter group: builds running now, the peak, the busy time.
#[derive(Debug, Default)]
struct Load {
    running: u32,
    peak: u32,
    since: Option<Instant>,
    busy: Duration,
}

impl Load {
    fn start(&mut self, now: Instant) {
        if self.running == 0 {
            self.since = Some(now);
        }
        self.running = self.running.saturating_add(1);
        self.peak = self.peak.max(self.running);
    }

    fn end(&mut self, now: Instant) {
        self.running = self.running.saturating_sub(1);
        if self.running == 0
            && let Some(since) = self.since.take()
        {
            self.busy = self
                .busy
                .saturating_add(now.saturating_duration_since(since));
        }
    }

    /// The busy time, a running stretch counted up to `now`.
    fn busy(&self, now: Instant) -> Duration {
        let open = self
            .since
            .map_or(Duration::ZERO, |s| now.saturating_duration_since(s));
        self.busy.saturating_add(open)
    }
}

#[derive(Default)]
struct State {
    waited: VecDeque<(u64, &'static str, Job)>,
    spare: VecDeque<(u64, &'static str, Job)>,
    all: Load,
    passes: Vec<(&'static str, Load)>,
}

impl State {
    /// `pass`'s counters (a new row the first time).
    fn pass(&mut self, pass: &'static str) -> Option<&mut Load> {
        if !self.passes.iter().any(|(p, _)| *p == pass) {
            self.passes.push((pass, Load::default()));
        }
        self.passes
            .iter_mut()
            .find(|(p, _)| *p == pass)
            .map(|(_, load)| load)
    }
}

#[derive(Default)]
struct Inner {
    state: Mutex<State>,
    wake: Condvar,
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A worker: takes jobs for the process's life.
    fn work(&self) {
        loop {
            let (pass, job) = {
                let mut state = self.lock();
                loop {
                    let next = state.waited.pop_front().or_else(|| state.spare.pop_front());
                    if let Some((_, pass, job)) = next {
                        let now = Instant::now();
                        state.all.start(now);
                        if let Some(load) = state.pass(pass) {
                            load.start(now);
                        }
                        break (pass, job);
                    }
                    state = self
                        .wake
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            };
            // A panicking build frees its worker; its own marks (the claim,
            // `BuildMark`) clean up as it unwinds.
            if catch_unwind(AssertUnwindSafe(job)).is_err() {
                tracing::warn!(pass, "a queued pipeline build panicked");
            }
            let now = Instant::now();
            let mut state = self.lock();
            state.all.end(now);
            if let Some(load) = state.pass(pass) {
                load.end(now);
            }
        }
    }
}

/// The queue and its workers (they live as long as the process).
pub(crate) struct BuildQueue {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for BuildQueue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BuildQueue { .. }")
    }
}

impl BuildQueue {
    /// A queue over `workers` threads (at least one).
    pub(crate) fn new(workers: usize) -> Self {
        let inner = Arc::new(Inner::default());
        for _ in 0..workers.max(1) {
            let worker = Arc::clone(&inner);
            let spawned = std::thread::Builder::new()
                .name("pipeline-build".to_owned())
                .stack_size(crate::mesh::registry::BUILD_STACK)
                .spawn(move || worker.work());
            if let Err(error) = spawned {
                tracing::warn!(%error, "a pipeline build worker would not start");
            }
        }
        Self { inner }
    }

    /// Queues `job` at `level`; `tag` names its key for [`Self::promote`],
    /// `pass` its counters.
    pub(crate) fn push(&self, tag: u64, level: Level, pass: &'static str, job: Job) {
        let mut state = self.inner.lock();
        match level {
            Level::Waited => state.waited.push_back((tag, pass, job)),
            Level::Spare => state.spare.push_back((tag, pass, job)),
        }
        drop(state);
        self.inner.wake.notify_one();
    }

    /// A draw now waits on the spare job `tag`: it moves to the end of the
    /// waited jobs. `false` when no spare job has that tag (running, done or
    /// never queued).
    pub(crate) fn promote(&self, tag: u64) -> bool {
        let mut state = self.inner.lock();
        let Some(at) = state.spare.iter().position(|(t, _, _)| *t == tag) else {
            return false;
        };
        if let Some(job) = state.spare.remove(at) {
            state.waited.push_back(job);
        }
        true
    }

    /// The most builds that ran at once, and the wall time with at least one
    /// running, in all and per pass (the first [`PASSES`] passes seen).
    pub(crate) fn load(&self) -> QueueLoad {
        let now = Instant::now();
        let state = self.inner.lock();
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let mut passes = [PassLoad::default(); PASSES];
        for (row, (pass, load)) in passes.iter_mut().zip(&state.passes) {
            *row = PassLoad {
                pass,
                peak: load.peak,
                busy_ms: ms(load.busy(now)),
            };
        }
        QueueLoad {
            peak: state.all.peak,
            busy_ms: ms(state.all.busy(now)),
            passes,
        }
    }
}

/// The process's queue.
static QUEUE: OnceLock<BuildQueue> = OnceLock::new();

/// The process's queue, started at the first record-time build.
pub(crate) fn global() -> &'static BuildQueue {
    QUEUE.get_or_init(|| BuildQueue::new(worker_count()))
}

/// The record-time builds so far, process-wide (beside
/// [`crate::PipelineStats`]): the most that ran at once and the wall time
/// with at least one running; with `PipelineStats::build_ms` they tell a slow
/// driver from an oversubscribed one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct QueueLoad {
    /// The most builds that ran at once.
    pub peak: u32,
    /// Wall time with at least one build running, milliseconds.
    pub busy_ms: f64,
    /// The same per pass (`"dx9s warm"`: the speculative effect warms).
    pub passes: [PassLoad; PASSES],
}

/// The process queue's counters; zeros before its first build.
#[must_use]
pub fn load() -> QueueLoad {
    QUEUE
        .get()
        .map_or_else(QueueLoad::default, BuildQueue::load)
}

/// A tag for `key` at `site` (a hash; a collision only reorders a promote).
pub(crate) fn tag(site: &str, key: &impl std::hash::Hash) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    site.hash(&mut hasher);
    key.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests;
