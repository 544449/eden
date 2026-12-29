//! The port screen's Port, run on a worker thread.
//!
//! [`PortJob::start`] runs `eden_store::port_game_dat_into` (the ingest, then
//! the provisioning record) on a thread of its own, never the window's. The
//! window polls it ([`PortJob::poll`]) and hands the machine its events:
//! [`Event::Progress`] as the walk passes each permille of the archive's
//! directory, then [`Event::JobDone`] or [`Event::JobFailed`] with a coded
//! [`Problem`] (`4501`, `5102`, `2501`, `4502`, else `5109`).
//!
//! **Cancel** ([`PortJob::cancel`], and dropping the job) stops the ingest
//! before its next record: what is batched is committed and the writer
//! closed, so the container stays valid and a later Port skips everything
//! already held. A stopped port writes no provisioning record and sends the
//! machine nothing (it has already left the job on its Cancel press).
//!
//! **"Delete the source archive when done"** removes exactly the request's
//! archive path, and only after a port that finished uncancelled with no
//! record failing to read; otherwise the file is kept and the outcome says
//! why.

use super::download::chain_text;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::thread::JoinHandle;

use eden_store::{IngestWatch, PortError, PortFailure};

use super::machine::{Event, Problem, code};

/// What to port, as `Request::PortGameDat` carries it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortSpec {
    /// The source archive.
    pub game_dat: PathBuf,
    /// The container folder (created there when it holds none).
    pub container: PathBuf,
    /// "Delete the source archive when done".
    pub delete_source: bool,
}

/// How a port ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortOutcome {
    /// Ported, and the provisioning record written.
    Ported {
        /// Directory records the archive listed.
        records: u64,
        /// Written by this run.
        ingested: u64,
        /// Already held byte-for-byte (a resumed port).
        already_held: u64,
        /// Records that would not read or decode.
        failed: u64,
        /// The delete-source box: `None` unticked, `Some(Ok)` deleted,
        /// `Some(Err(why))` kept.
        source_deleted: Option<Result<(), String>>,
    },
    /// Cancel stopped it after `done` of `total` records.
    Cancelled {
        /// Records reached.
        done: u64,
        /// Records listed.
        total: u64,
    },
    /// A fault stopped it; the coded line the machine shows.
    Failed(Problem),
}

/// One message from the worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortUpdate {
    /// Records `done` of `total`.
    Progress {
        /// Records reached.
        done: u64,
        /// Records listed.
        total: u64,
    },
    /// The worker's last word.
    Finished(PortOutcome),
}

impl PortUpdate {
    /// The machine's event for it; a cancelled port sends none.
    #[must_use]
    pub fn event(&self) -> Option<Event> {
        match self {
            Self::Progress { done, total } => Some(Event::Progress {
                done: *done,
                total: *total,
            }),
            Self::Finished(PortOutcome::Ported {
                source_deleted: Some(Err(_)),
                ..
            }) => Some(Event::PortDoneSourceKept),
            Self::Finished(PortOutcome::Ported { .. }) => Some(Event::JobDone),
            Self::Finished(PortOutcome::Failed(problem)) => Some(Event::JobFailed(problem.clone())),
            Self::Finished(PortOutcome::Cancelled { .. }) => None,
        }
    }
}

/// The ingest's watch: progress into the channel, one message per permille
/// (and the last record), and the shared cancel flag.
struct ChannelWatch {
    tx: Sender<PortUpdate>,
    cancel: Arc<AtomicBool>,
    sent: Option<u64>,
    last: (u64, u64),
}

impl IngestWatch for ChannelWatch {
    fn progress(&mut self, done: u64, total: u64) {
        self.last = (done, total);
        let permille = if total == 0 {
            0
        } else {
            u64::try_from(
                u128::from(done.min(total))
                    .saturating_mul(1000)
                    .checked_div(u128::from(total))
                    .unwrap_or(0),
            )
            .unwrap_or(1000)
        };
        if self.sent != Some(permille) || done == total {
            self.sent = Some(permille);
            let _gone = self.tx.send(PortUpdate::Progress { done, total });
        }
    }

    fn cancelled(&mut self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// A port running on its own thread.
#[derive(Debug)]
pub struct PortJob {
    cancel: Arc<AtomicBool>,
    rx: Receiver<PortUpdate>,
    handle: Option<JoinHandle<()>>,
    finished: bool,
}

impl PortJob {
    /// Starts porting `spec` on a new thread.
    #[must_use]
    pub fn start(spec: PortSpec) -> Self {
        Self::spawn(spec, Arc::new(AtomicBool::new(false)))
    }

    /// [`PortJob::start`] with `cancel` as its flag (a test sets it first).
    fn spawn(spec: PortSpec, cancel: Arc<AtomicBool>) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let flag = Arc::clone(&cancel);
        let worker = move || {
            let outcome = run(&spec, tx.clone(), flag);
            let _gone = tx.send(PortUpdate::Finished(outcome));
        };
        let handle = std::thread::Builder::new()
            .name("eden-port".to_owned())
            .spawn(worker);
        match handle {
            Ok(handle) => Self {
                cancel,
                rx,
                handle: Some(handle),
                finished: false,
            },
            Err(error) => {
                // No thread: the job fails at once, on the screen.
                let (tx, rx) = std::sync::mpsc::channel();
                let _gone = tx.send(PortUpdate::Finished(PortOutcome::Failed(Problem {
                    code: code::SESSION_ERROR,
                    message: format!("The port could not start: {error}"),
                })));
                Self {
                    cancel,
                    rx,
                    handle: None,
                    finished: false,
                }
            }
        }
    }

    /// Asks the worker to stop before its next record.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Everything the worker sent since the last poll, the progress messages
    /// coalesced to the newest; the outcome last.
    pub fn poll(&mut self) -> Vec<PortUpdate> {
        let mut out = Vec::new();
        let mut progress = None;
        while let Ok(update) = self.rx.try_recv() {
            match update {
                PortUpdate::Progress { .. } => progress = Some(update),
                PortUpdate::Finished(_) => {
                    out.extend(progress.take());
                    out.push(update);
                    self.finished = true;
                }
            }
        }
        out.extend(progress);
        out
    }

    /// Whether the outcome has been polled.
    #[must_use]
    pub const fn is_finished(&self) -> bool {
        self.finished
    }
}

impl Drop for PortJob {
    /// Stops the worker and waits for it: the writer closes cleanly before
    /// the job is gone.
    fn drop(&mut self) {
        self.cancel();
        if let Some(handle) = self.handle.take() {
            let _joined = handle.join();
        }
    }
}

/// The worker's body.
fn run(spec: &PortSpec, tx: Sender<PortUpdate>, cancel: Arc<AtomicBool>) -> PortOutcome {
    let mut watch = ChannelWatch {
        tx,
        cancel,
        sent: None,
        last: (0, 0),
    };
    let started = std::time::Instant::now();
    match eden_store::port_game_dat_into(&spec.container, &spec.game_dat, &mut watch) {
        Ok((report, _record)) => {
            let source_deleted = spec.delete_source.then(|| {
                // A Cancel pressed after the last record (the window had not
                // polled the outcome yet) still keeps the source.
                if watch.cancel.load(Ordering::Relaxed) {
                    return Err("kept: the port was cancelled".to_owned());
                }
                if report.failed != 0 {
                    return Err(format!(
                        "kept: {} files would not read, so the source still holds data the \
                         container lacks",
                        report.failed
                    ));
                }
                std::fs::remove_file(&spec.game_dat).map_err(|e| e.to_string())
            });
            tracing::info!(
                records = report.directory_records,
                ingested = report.ingested,
                already_held = report.already_held,
                failed = report.failed,
                seconds = started.elapsed().as_secs_f64(),
                source_deleted = ?source_deleted.as_ref().map(Result::is_ok),
                "launcher port finished"
            );
            PortOutcome::Ported {
                records: report.directory_records,
                ingested: report.ingested,
                already_held: report.already_held,
                failed: report.failed,
                source_deleted,
            }
        }
        Err(error) => match error.failure() {
            PortFailure::Cancelled => PortOutcome::Cancelled {
                done: watch.last.0,
                total: watch.last.1,
            },
            failure => {
                tracing::warn!(?failure, error = %chain_text(&error), "launcher port failed");
                PortOutcome::Failed(problem_of(failure, &error, spec))
            }
        },
    }
}

/// The coded line for a port that stopped.
fn problem_of(failure: PortFailure, error: &PortError, spec: &PortSpec) -> Problem {
    let (code, message) = match failure {
        PortFailure::SourceLocked => (
            code::GAME_DAT_LOCKED,
            "Gw.dat is being used by another program. Close the game and press Port again, \
             or port a copy."
                .to_owned(),
        ),
        PortFailure::SourceMissing => (
            code::NO_GAME_DAT,
            format!("Gw.dat was not found at {}.", spec.game_dat.display()),
        ),
        PortFailure::NotAnArchive => (
            code::NOT_AN_ARCHIVE,
            format!(
                "This file is not the game data (Gw.dat), or it is damaged ({}).",
                chain_text(error)
            ),
        ),
        PortFailure::WriterTaken => (
            code::WRITER_TAKEN,
            "Another program is writing Eden's data. Close it and press Port again.".to_owned(),
        ),
        PortFailure::Cancelled | PortFailure::Other => (
            code::SESSION_ERROR,
            format!("Porting Gw.dat stopped: {}.", chain_text(error)),
        ),
    };
    Problem { code, message }
}

#[cfg(test)]
mod tests;
