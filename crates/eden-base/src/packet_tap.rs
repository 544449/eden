//! GWToolbox's Packet Logger reads the live journal
//! (`eden_core::journal`, the one record of every game and auth message the
//! links already make); this is the journal sink's second reader, beside
//! `EDEN_LIVE_JOURNAL`'s file (`ui_flow::journal`). While the logger is on
//! ([`arm`]) each entry is queued with its UTC time (`FILETIME`); the world
//! UI takes the queue each frame ([`drain`]). Off, nothing is kept. No
//! payload byte reaches it that the journal itself would not hold, and
//! nothing here is written to a file.
//!
//! Eden-original; no reference-project provenance.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use eden_core::journal::{JournalEntry, JournalSink};

/// The most entries kept between two drains (**OURS**); older ones go.
const QUEUE_MAX: usize = 4096;

/// The queue and its switch.
#[derive(Debug, Default)]
struct Tap {
    armed: AtomicBool,
    /// The live link's build id (0: none yet).
    build: AtomicU32,
    queue: Mutex<VecDeque<(u64, JournalEntry)>>,
}

static TAP: OnceLock<Tap> = OnceLock::new();

fn tap() -> &'static Tap {
    TAP.get_or_init(Tap::default)
}

/// The live run's journal sink: `inner` (the file's, when set) and then the
/// tap. `build_id` numbers the game link's `StoC` messages
/// (`eden_link::opcode_names`).
pub fn sink(inner: Option<JournalSink>, build_id: u32) -> JournalSink {
    tap().build.store(build_id, Ordering::Relaxed);
    Arc::new(move |entry: JournalEntry| {
        if let Some(inner) = inner.as_ref() {
            inner(entry);
        }
        let t = tap();
        if !t.armed.load(Ordering::Relaxed) {
            return;
        }
        let at = eden_client::player_stats::filetime_now();
        let mut q = t
            .queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if q.len() >= QUEUE_MAX {
            q.pop_front();
        }
        q.push_back((at, entry));
    })
}

/// Keeps entries from now on (`logger_enabled`), or stops and drops the
/// queue.
pub fn arm(on: bool) {
    let t = tap();
    if t.armed.swap(on, Ordering::Relaxed) != on && !on {
        t.queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }
}

/// The entries since the last call, oldest first, each with its UTC
/// `FILETIME`.
pub fn drain() -> Vec<(u64, JournalEntry)> {
    tap()
        .queue
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .drain(..)
        .collect()
}

/// The block list every live game link reads
/// (`eden_link::block_list`), set by the Packet Logger window.
pub fn block_list() -> Arc<eden_link::block_list::BlockList> {
    static LIST: OnceLock<Arc<eden_link::block_list::BlockList>> = OnceLock::new();
    Arc::clone(LIST.get_or_init(Arc::default))
}

/// The live link's build id; `None` before a live run starts.
pub fn build_id() -> Option<u32> {
    Some(tap().build.load(Ordering::Relaxed)).filter(|&b| b != 0)
}
