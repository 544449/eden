//! The per-agent stages of [`super::AgentScene`] on the
//! render workers.
//!
//! `eden-client` does not depend on `eden-render`: its pool comes in through
//! [`AgentWorkers`], and [`map_on`] runs a job over items, in order, on those
//! threads or (none, or a small crowd) on the calling one. A job only ever
//! touches its own item's state, and its results are returned in item order,
//! so the output does not depend on the thread count.

use std::sync::{Mutex, PoisonError};

/// Threads to run per-agent work on.
pub trait AgentWorkers: Sync {
    /// `work(at)` once for every `at` in `0..count`, on any threads; returns
    /// when every call has finished.
    fn for_each(&self, count: usize, work: &(dyn Fn(usize) + Sync));
}

/// Fewer items than this stay on the calling thread: waking the workers
/// costs more than a handful of agents' work (the threshold is Eden's).
const PARALLEL_MIN_ITEMS: usize = 8;

/// `f` over `items`, the results in item order.
pub fn map_on<T: Sync, R: Send>(
    workers: Option<&dyn AgentWorkers>,
    items: &[T],
    f: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    let Some(workers) = workers.filter(|_| items.len() >= PARALLEL_MIN_ITEMS) else {
        return items.iter().map(f).collect();
    };
    let slots: Vec<Mutex<Option<R>>> = items.iter().map(|_| Mutex::new(None)).collect();
    workers.for_each(items.len(), &|at| {
        if let (Some(item), Some(slot)) = (items.get(at), slots.get(at)) {
            let out = f(item);
            *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(out);
        }
    });
    slots
        .into_iter()
        .zip(items)
        .map(|(slot, item)| {
            slot.into_inner()
                .unwrap_or_else(PoisonError::into_inner)
                .unwrap_or_else(|| f(item))
        })
        .collect()
}

/// `f` on each of `items` (each taken whole, so a job may hold `&mut`
/// state), on `workers` or the calling thread like [`map_on`] (the
/// prop effects' per-instance step).
pub fn for_each_mut_on<T: Send>(
    workers: Option<&dyn AgentWorkers>,
    mut items: Vec<T>,
    f: impl Fn(&mut T) + Sync,
) {
    let Some(workers) = workers.filter(|_| items.len() >= PARALLEL_MIN_ITEMS) else {
        items.iter_mut().for_each(f);
        return;
    };
    let slots: Vec<Mutex<&mut T>> = items.iter_mut().map(Mutex::new).collect();
    workers.for_each(slots.len(), &|at| {
        if let Some(slot) = slots.get(at) {
            f(&mut slot.lock().unwrap_or_else(PoisonError::into_inner));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Runs the items in reverse, each on its own thread, and counts calls.
    struct Reversed(AtomicUsize);

    impl AgentWorkers for Reversed {
        fn for_each(&self, count: usize, work: &(dyn Fn(usize) + Sync)) {
            self.0.fetch_add(1, Ordering::Relaxed);
            std::thread::scope(|scope| {
                for at in (0..count).rev() {
                    scope.spawn(move || work(at));
                }
            });
        }
    }

    #[test]
    fn results_keep_item_order_and_a_small_list_stays_on_this_thread() {
        let pool = Reversed(AtomicUsize::new(0));
        let dyn_pool: &dyn AgentWorkers = &pool;
        let many: Vec<usize> = (0..PARALLEL_MIN_ITEMS * 3).collect();
        let doubled = map_on(Some(dyn_pool), &many, |&n| n * 2);
        assert_eq!(doubled, many.iter().map(|n| n * 2).collect::<Vec<_>>());
        assert_eq!(pool.0.load(Ordering::Relaxed), 1);
        let few: Vec<usize> = (0..PARALLEL_MIN_ITEMS - 1).collect();
        let doubled = map_on(Some(dyn_pool), &few, |&n| n * 2);
        assert_eq!(doubled, few.iter().map(|n| n * 2).collect::<Vec<_>>());
        assert_eq!(
            pool.0.load(Ordering::Relaxed),
            1,
            "under the threshold, no pool"
        );
        assert_eq!(map_on(None, &many, |&n| n + 1)[0], 1);
    }
}
