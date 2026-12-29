//! Check / repair data's first half: every stored file read back, on worker
//! threads.
//!
//! [`CheckJob::start`] runs [`eden_store::check_container`] on a few threads
//! ([`threads`]) and never on the window's. It needs no connection, takes no
//! writer and writes nothing. The window polls it ([`CheckJob::poll`]) and
//! hands the machine its events: [`Event::Progress`] in files, one per
//! permille, then [`Event::CheckDone`], or [`Event::JobFailed`] when the
//! container does not open.
//!
//! [`CheckJob::cancel`] (the screen's Stop) ends it before the next file; the
//! outcome still comes, with what was read so far. Dropping the job does the
//! same and waits.
//!
//! The damaged files' ids are in the log, and with the job for the repair
//! ([`CheckJob::take_damaged`]).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::thread::JoinHandle;

use eden_core::AssetId;

use super::machine::{CheckedFiles, Event, Problem, code};

#[cfg(test)]
mod tests;

/// The most threads that read; more gain little on a disk.
const MAX_THREADS: usize = 4;

/// How many threads read: half the processor's, so the PC stays usable.
fn threads() -> usize {
    std::thread::available_parallelism()
        .map_or(1, |n| n.get().checked_div(2).unwrap_or(1))
        .clamp(1, MAX_THREADS)
}

/// One event from the worker, with the damaged files when it is the last.
type Message = (Event, Vec<AssetId>);

/// A check running on threads of its own.
#[derive(Debug)]
pub struct CheckJob {
    cancel: Arc<AtomicBool>,
    rx: Receiver<Message>,
    handle: Option<JoinHandle<()>>,
    finished: bool,
    damaged: Vec<AssetId>,
}

impl CheckJob {
    /// Starts reading the container at `container`.
    #[must_use]
    pub fn start(container: PathBuf) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let flag = Arc::clone(&cancel);
        // Not started: `poll` finds the channel closed and says so.
        let handle = std::thread::Builder::new()
            .name("eden-check".to_owned())
            .spawn(move || {
                let end = run(&container, &tx, &flag);
                let _gone = tx.send(end);
            })
            .ok();
        Self {
            cancel,
            rx,
            handle,
            finished: false,
            damaged: Vec::new(),
        }
    }

    /// The damaged files, once the outcome has been polled.
    #[must_use]
    pub fn take_damaged(&mut self) -> Vec<AssetId> {
        std::mem::take(&mut self.damaged)
    }

    /// Asks the threads to stop before their next file.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// The machine's events since the last poll, the progress coalesced to
    /// the furthest; the outcome last.
    pub fn poll(&mut self) -> Vec<Event> {
        let mut furthest: Option<(u64, u64)> = None;
        let mut end = None;
        while !self.finished {
            match self.rx.try_recv() {
                Ok((Event::Progress { done, total }, _)) => {
                    furthest = furthest.max(Some((done, total)));
                }
                Ok((event, damaged)) => {
                    end = Some(event);
                    self.damaged = damaged;
                    self.finished = true;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.finished = true;
                    end = Some(Event::JobFailed(Problem {
                        code: code::SESSION_ERROR,
                        message: "Checking the game data stopped. The log has the details."
                            .to_owned(),
                    }));
                }
            }
        }
        let progress = furthest.map(|(done, total)| Event::Progress { done, total });
        progress.into_iter().chain(end).collect()
    }

    /// Whether the outcome has been polled.
    #[must_use]
    pub const fn is_finished(&self) -> bool {
        self.finished
    }
}

impl Drop for CheckJob {
    fn drop(&mut self) {
        self.cancel();
        if let Some(handle) = self.handle.take() {
            let _joined = handle.join();
        }
    }
}

/// The worker's body: the last event.
fn run(container: &Path, tx: &Sender<Message>, cancel: &AtomicBool) -> Message {
    let started = std::time::Instant::now();
    let next_permille = AtomicU64::new(0);
    let progress = |done: u64, total: u64| {
        let permille = done
            .saturating_mul(1000)
            .checked_div(total)
            .unwrap_or_default();
        let next = permille.saturating_add(1);
        if next_permille.fetch_max(next, Ordering::Relaxed) < next || done == total {
            let _gone = tx.send((Event::Progress { done, total }, Vec::new()));
        }
    };
    let stop = || cancel.load(Ordering::Relaxed);
    match eden_store::check_container(container, threads(), &progress, &stop) {
        Ok(report) => {
            tracing::info!(
                files = report.records,
                checked = report.checked,
                damaged = report.damaged.len(),
                stopped = report.stopped,
                threads = threads(),
                seconds = started.elapsed().as_secs_f64(),
                "game data check ended"
            );
            let files = CheckedFiles {
                checked: report.checked,
                total: report.records,
                damaged: u64::try_from(report.damaged.len()).unwrap_or(u64::MAX),
                stopped: report.stopped,
            };
            (Event::CheckDone(files), report.damaged)
        }
        Err(error) => {
            tracing::warn!(%error, ?error, "the game data does not open for the check");
            let problem = Problem {
                code: code::SESSION_ERROR,
                message: "The game data could not be opened. The log has the details.".to_owned(),
            };
            (Event::JobFailed(problem), Vec::new())
        }
    }
}
