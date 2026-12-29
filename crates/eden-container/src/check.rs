//! The whole container read back: which records are damaged.
//!
//! [`Container::verify`] stops at its first fault; this goes on, over a few
//! threads, and names every record that does not read. It writes nothing and
//! takes no writer, so it runs beside one.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use eden_core::AssetId;

use crate::container::Container;
use crate::error::ContainerError;
use crate::format::index::IndexEntry;

/// The damaged records each thread logs; a lost disk would log every one.
const MAX_LOGGED: usize = 100;

/// What [`Container::check`] found.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct CheckReport {
    /// Live records the container held when the check started.
    pub records: u64,
    /// Those read before the end, or before the stop.
    pub checked: u64,
    /// The ones that do not read back as they were written, ascending.
    pub damaged: Vec<AssetId>,
    /// `stop` ended it before the last record.
    pub stopped: bool,
}

impl Container {
    /// Reads every live record as [`Self::read`] does (both hashes) on
    /// `threads` threads, in the order they lie on the disk.
    ///
    /// `progress` gets `(0, all)` first and then the count after each record,
    /// from the thread that read it (so two counts may arrive swapped).
    /// `stop` is asked before each record.
    ///
    /// A record a writer replaces meanwhile is read as it then is; one it
    /// removes is not damaged.
    pub fn check(
        &self,
        threads: usize,
        progress: &(dyn Fn(u64, u64) + Sync),
        stop: &(dyn Fn() -> bool + Sync),
    ) -> CheckReport {
        let mut entries: Vec<IndexEntry> = self
            .index_clone()
            .entries()
            .iter()
            .filter(|e| !e.tombstone)
            .copied()
            .collect();
        entries.sort_unstable_by_key(|e| (e.segment, e.offset.get()));
        let records = u64::try_from(entries.len()).unwrap_or(u64::MAX);
        progress(0, records);

        let next = AtomicUsize::new(0);
        let checked = AtomicU64::new(0);
        let stopped = AtomicBool::new(false);
        let work = || {
            let mut damaged = Vec::new();
            while let Some(entry) = entries.get(next.fetch_add(1, Ordering::Relaxed)) {
                if stopped.load(Ordering::Relaxed) || stop() {
                    stopped.store(true, Ordering::Relaxed);
                    break;
                }
                match self.read(entry.id) {
                    Ok(_) | Err(ContainerError::NotFound(_)) => {}
                    Err(error) => {
                        if damaged.len() < MAX_LOGGED {
                            tracing::warn!(id = %entry.id, %error, "a stored file is damaged");
                        }
                        damaged.push(entry.id);
                    }
                }
                let done = checked.fetch_add(1, Ordering::Relaxed).saturating_add(1);
                progress(done, records);
            }
            damaged
        };
        let mut damaged: Vec<AssetId> = std::thread::scope(|scope| {
            // This thread is one of them.
            let others: Vec<_> = (1..threads).map(|_| scope.spawn(work)).collect();
            let mut all = work();
            for other in others {
                match other.join() {
                    Ok(found) => all.extend(found),
                    Err(panic) => std::panic::resume_unwind(panic),
                }
            }
            all
        });
        damaged.sort_unstable();
        CheckReport {
            records,
            checked: checked.into_inner(),
            damaged,
            stopped: stopped.into_inner(),
        }
    }
}
