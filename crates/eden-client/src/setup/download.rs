//! The download screen "Download game data", run on a worker
//! thread.
//!
//! [`DownloadJob::start`] runs [`crate::image::fill`], `-image`'s own survey
//! and fetch, over a chain the caller opens: `eden-cli` opens the container
//! joined to the file service with the session's permit ([`open_live`]:
//! the launcher's code opens no socket, the mint site does), a test opens a
//! scripted service. The window polls the job ([`DownloadJob::poll`]) and
//! hands the machine its events:
//!
//! - **the survey, then the total.** Before the dependency table lands there
//!   is no denominator (`image.rs` "The two phases"), so the machine is sent
//!   `Progress { done: 0, total: 0 }`, which it draws as the bar at its start
//!   with no count; after it, [`DownloadUpdate::event`] counts files at each
//!   permille, and the launcher's [`ByteMeter`] sends bytes on a timer instead.
//! - **pause and resume.** [`DownloadJob::pause`] (the screen's Pause, and
//!   dropping the job) stops between assets; what is fetched is committed and
//!   the container closed cleanly. A later Download skips everything held
//!   (`image.rs` "Resumability"). A paused job sends the machine nothing.
//! - **the background download** (play while it downloads) runs again after a
//!   failure, a dropped connection included ([`DownloadJob::start_retrying`]);
//!   only a pause, the session's end or another writer stops it.
//! - **the repair** (Check / repair's second half, [`DownloadJob::start_repair`]) is the same
//!   fill, which also replaces the files the check found damaged, counted in the missing and
//!   the damaged ones ([`DownloadUpdate::repair_event`]); its failure is a line of the result.
//! - **the outcome:** `JobDone`, or `JobFailed` with a coded [`Problem`]
//!   (`4502` writer taken, `5106` free space, else `5109`).
//!
//! The origin is written by the chain itself: the announcement records
//! `service-stream0`, or `mixed` over a ported container
//! (`eden_store::DataOrigin`); [`recorded_origin`] reads it back for the home screen.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::image::{Cancel, FillChain, FillStatus, ImageError, Progress, RepairCounts, Updates};
use crate::session::flow::LiveDial;

use super::machine::{Event, Origin, Problem, code, human_bytes};

#[cfg(test)]
mod tests;

/// A full container's size on disk, 4,181,866,018 bytes; another build's data
/// may differ by a little.
pub const FULL_IMAGE_BYTES: u64 = 4_181_866_018;

/// Opens the chain on the worker; its error is the line the problem screen shows.
pub type OpenChain = Box<dyn FnOnce() -> Result<Box<dyn FillChain>, Problem> + Send>;

/// Opens the chain again for each run of a retrying download
/// ([`DownloadJob::start_retrying`]).
pub type RetryChain = Box<dyn Fn() -> Result<Box<dyn FillChain>, Problem> + Send>;

/// The wait before the background download's `failures`-th new run: 5 s, doubling, at most
/// a minute (Eden's numbers; the file service's own connect pacing runs underneath).
#[must_use]
pub fn retry_delay(failures: u32) -> Duration {
    let doubled = 5_u64.saturating_mul(1_u64 << failures.saturating_sub(1).min(4));
    Duration::from_secs(doubled.min(60))
}

/// How a download ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadOutcome {
    /// Every surveyed asset accounted for.
    Filled {
        /// Fetched by this run.
        assets: u64,
        /// Already held (a resumed run).
        already_held: u64,
        /// Ids the service did not serve.
        not_served: u64,
    },
    /// A repair saw to every missing and every damaged file.
    Repaired(RepairCounts),
    /// Pause stopped it after `done` assets.
    Paused {
        /// Assets accounted for.
        done: u64,
    },
    /// A fault stopped it.
    Failed(Problem),
}

/// One message from the worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadUpdate {
    /// The phase and counts.
    Status(FillStatus),
    /// The worker's last word.
    Finished(DownloadOutcome),
}

impl DownloadUpdate {
    /// The machine's event; a paused job sends none.
    #[must_use]
    pub fn event(&self) -> Option<Event> {
        match self {
            Self::Status(status) => Some(match status.total {
                Some(total) => Event::Progress {
                    done: status.done,
                    total,
                },
                None => Event::Progress { done: 0, total: 0 },
            }),
            Self::Finished(DownloadOutcome::Filled { .. }) => Some(Event::JobDone),
            Self::Finished(DownloadOutcome::Failed(problem)) => {
                Some(Event::JobFailed(problem.clone()))
            }
            Self::Finished(DownloadOutcome::Paused { .. } | DownloadOutcome::Repaired(_)) => None,
        }
    }

    /// The machine's event when the download is Check / repair's: the counts are of the
    /// missing and the damaged files alone, with no total while they are not known or there
    /// are none.
    #[must_use]
    pub fn repair_event(&self) -> Option<Event> {
        match self {
            Self::Status(FillStatus {
                total: Some(total),
                done,
                held,
                ..
            }) => Some(Event::Progress {
                done: done.saturating_sub(*held),
                total: total.saturating_sub(*held),
            }),
            Self::Finished(DownloadOutcome::Repaired(counts)) => Some(Event::RepairDone(*counts)),
            Self::Status(_) | Self::Finished(_) => self.event(),
        }
    }
}

/// A download running on its own thread.
#[derive(Debug)]
pub struct DownloadJob {
    cancel: Cancel,
    rx: Receiver<DownloadUpdate>,
    handle: Option<JoinHandle<()>>,
    finished: bool,
}

impl DownloadJob {
    /// Starts the fill on a new thread over the chain `open` opens there.
    #[must_use]
    pub fn start(open: OpenChain) -> Self {
        Self::start_work(move |tx, flag| run(open, tx, flag, &Purpose::Download))
    }

    /// [`Self::start`] for Check / repair: the files the container lacks, and the `damaged`
    /// ones it holds.
    #[must_use]
    pub fn start_repair(open: OpenChain, damaged: Vec<eden_core::AssetId>) -> Self {
        Self::start_work(move |tx, flag| run(open, tx, flag, &Purpose::Repair(damaged)))
    }

    /// [`Self::start`] for the background download: a run that fails (one dropped file
    /// connection ends a run at the file service's stall bound) is opened and run again
    /// after `delay(failures)`, until it fills or is paused. Only another program holding
    /// the writer ends it for good.
    #[must_use]
    pub fn start_retrying(open: RetryChain, delay: fn(u32) -> Duration) -> Self {
        Self::start_work(move |tx, flag| run_retrying(&open, tx, flag, delay))
    }

    fn start_work(
        work: impl FnOnce(&Sender<DownloadUpdate>, &Cancel) -> DownloadOutcome + Send + 'static,
    ) -> Self {
        let cancel = Cancel::new();
        let (tx, rx) = std::sync::mpsc::channel();
        let flag = cancel.clone();
        let worker = move || {
            let outcome = work(&tx, &flag);
            let _gone = tx.send(DownloadUpdate::Finished(outcome));
        };
        let handle = std::thread::Builder::new()
            .name("eden-download".to_owned())
            .spawn(worker);
        match handle {
            Ok(handle) => Self {
                cancel,
                rx,
                handle: Some(handle),
                finished: false,
            },
            Err(error) => {
                let (tx, rx) = std::sync::mpsc::channel();
                let _gone = tx.send(DownloadUpdate::Finished(DownloadOutcome::Failed(Problem {
                    code: code::SESSION_ERROR,
                    message: format!("The download could not start: {error}"),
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

    /// Asks the worker to stop after the assets in flight.
    pub fn pause(&self) {
        self.cancel.stop();
    }

    /// Everything the worker sent since the last poll, the statuses
    /// coalesced to the newest (a phase change is kept); the outcome last.
    pub fn poll(&mut self) -> Vec<DownloadUpdate> {
        let mut out: Vec<DownloadUpdate> = Vec::new();
        while let Ok(update) = self.rx.try_recv() {
            if let DownloadUpdate::Status(now) = &update
                && let Some(DownloadUpdate::Status(last)) = out.last()
                && last.phase == now.phase
            {
                out.pop();
            }
            if matches!(update, DownloadUpdate::Finished(_)) {
                self.finished = true;
            }
            out.push(update);
        }
        out
    }

    /// Whether the outcome has been polled.
    #[must_use]
    pub const fn is_finished(&self) -> bool {
        self.finished
    }
}

impl Drop for DownloadJob {
    /// Pauses the worker and waits for it: the container closes cleanly
    /// before the job is gone.
    fn drop(&mut self) {
        self.pause();
        if let Some(handle) = self.handle.take() {
            let _joined = handle.join();
        }
    }
}

/// The announced game program, fetched alone (the Gw.exe screen's "Download it"): its file
/// id and bytes, kept in the container too.
pub type FetchedExe = Result<(u32, Vec<u8>), Problem>;

/// [`fetch_exe`] on its own thread, polled as a [`DownloadJob`] is.
#[derive(Debug)]
pub struct ExeJob {
    rx: Receiver<FetchedExe>,
    handle: Option<JoinHandle<()>>,
}

impl ExeJob {
    /// Starts the fetch over the chain `open` opens on the worker.
    #[must_use]
    pub fn start(open: OpenChain) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let handle = std::thread::Builder::new()
            .name("eden-fetch-exe".to_owned())
            .spawn(move || {
                let _gone = tx.send(fetch_exe(open));
            })
            .ok();
        Self { rx, handle }
    }

    /// The outcome once the worker has it; a worker that ended without one failed.
    pub fn poll(&mut self) -> Option<FetchedExe> {
        let done = match self.rx.try_recv() {
            Ok(fetched) => Some(fetched),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(Problem {
                code: code::SESSION_ERROR,
                message: "Downloading the game program stopped.".to_owned(),
            })),
        };
        if done.is_some()
            && let Some(handle) = self.handle.take()
        {
            let _joined = handle.join();
        }
        done
    }
}

/// The executable the file service announces, fetched through the chain (stored in its
/// container) and returned with its file id; the chain is closed cleanly on every path.
///
/// # Errors
///
/// The coded line for the Gw.exe screen's problem.
pub fn fetch_exe(open: OpenChain) -> FetchedExe {
    let chain = open()?;
    let fetched = (|| {
        let ids = chain
            .server_ids(crate::image::ANNOUNCE_TIMEOUT)
            .map_err(|error| ImageError::NoAnnouncement { error })?;
        let id = ids.latest_exe().ok_or(ImageError::SurveyEmpty)?;
        let request = eden_store::FetchRequest::one_off(id);
        let asset = eden_store::block_on(chain.source().fetch(request))
            .map_err(|error| ImageError::Provisioning { id, error })?;
        Ok::<_, ImageError>((ids.latest_exe_id, asset.bytes.to_vec()))
    })();
    if let Err(error) = chain.checkpoint() {
        tracing::warn!(%error, "could not publish an index snapshot after the exe fetch");
    }
    if let Err(error) = chain.close() {
        tracing::warn!(%error, "could not record a clean close after the exe fetch");
    }
    fetched.map_err(|error| {
        tracing::warn!(error = %chain_text(&error), "the game program fetch failed");
        Problem {
            code: code::SESSION_ERROR,
            message: format!(
                "Downloading the game program stopped: {}.",
                chain_text(&error)
            ),
        }
    })
}

/// [`run`] until it fills or is paused; a failure waits `delay(failures)` (a pause cuts
/// the wait) and runs again, except another program holding the writer.
fn run_retrying(
    open: &RetryChain,
    tx: &Sender<DownloadUpdate>,
    cancel: &Cancel,
    delay: fn(u32) -> Duration,
) -> DownloadOutcome {
    let mut failures = 0_u32;
    loop {
        let outcome = run(open, tx, cancel, &Purpose::Download);
        let DownloadOutcome::Failed(problem) = &outcome else {
            return outcome;
        };
        if problem.code == code::WRITER_TAKEN || cancel.stopped() {
            return outcome;
        }
        failures = failures.saturating_add(1);
        let wait = delay(failures);
        tracing::warn!(
            attempt = failures,
            seconds = wait.as_secs(),
            "background download: runs again after a failure"
        );
        let until = Instant::now()
            .checked_add(wait)
            .unwrap_or_else(Instant::now);
        while Instant::now() < until {
            if cancel.stopped() {
                return outcome;
            }
            std::thread::sleep(Duration::from_millis(100).min(wait));
        }
    }
}

/// What a run is for: how long it waits for the service, and its failures' words.
#[derive(Debug, PartialEq, Eq)]
enum Purpose {
    Download,
    /// Check / repair, with the damaged files.
    Repair(Vec<eden_core::AssetId>),
}

/// How long the repair waits for the service: someone is watching, and the check's result
/// waits behind it.
const REPAIR_ANNOUNCE: Duration = Duration::from_secs(30);

/// The worker's body.
fn run(
    open: impl FnOnce() -> Result<Box<dyn FillChain>, Problem>,
    tx: &Sender<DownloadUpdate>,
    cancel: &Cancel,
    purpose: &Purpose,
) -> DownloadOutcome {
    let status = tx.clone();
    let mut progress = Progress::observed(move |s| {
        let _gone = status.send(DownloadUpdate::Status(s));
    });
    progress.enter(crate::image::Phase::Connecting);
    let chain = match open() {
        Ok(chain) => chain,
        Err(problem) if *purpose == Purpose::Download => return DownloadOutcome::Failed(problem),
        Err(problem) => {
            tracing::warn!(code = problem.code, message = %problem.message, "repair not started");
            return DownloadOutcome::Failed(repair_problem(problem.code, None));
        }
    };
    let started = std::time::Instant::now();
    // The seed is not extracted; the table names every seed id (`Updates`).
    let updates = Updates::Bootstrap { seed: Vec::new() };
    let (announce, damaged) = match purpose {
        Purpose::Download => (crate::image::ANNOUNCE_TIMEOUT, &[][..]),
        Purpose::Repair(damaged) => (REPAIR_ANNOUNCE, damaged.as_slice()),
    };
    match crate::image::fill_within(chain, updates, &mut progress, cancel, announce, damaged) {
        Ok(outcome) => {
            let r = outcome.report;
            tracing::info!(
                assets = r.assets,
                already_held = r.already_held,
                not_served = r.not_served,
                complete = r.complete,
                repaired = outcome.repair.repaired,
                still_damaged = outcome.repair.still_damaged,
                wire_bytes = outcome.wire_bytes,
                seconds = started.elapsed().as_secs_f64(),
                "launcher download stopped"
            );
            if r.complete && *purpose != Purpose::Download {
                DownloadOutcome::Repaired(outcome.repair)
            } else if r.complete {
                DownloadOutcome::Filled {
                    assets: r.assets,
                    already_held: r.already_held,
                    not_served: r.not_served,
                }
            } else {
                DownloadOutcome::Paused {
                    done: r
                        .assets
                        .saturating_add(r.already_held)
                        .saturating_add(r.not_served),
                }
            }
        }
        // Stopped while it waited for the service.
        Err(ImageError::NoAnnouncement { .. }) if cancel.stopped() => {
            DownloadOutcome::Paused { done: 0 }
        }
        Err(error) => {
            tracing::warn!(error = %chain_text(&error), "launcher download failed");
            let problem = problem_of(&error);
            DownloadOutcome::Failed(match purpose {
                Purpose::Download => problem,
                Purpose::Repair(_) => repair_problem(problem.code, Some(&error)),
            })
        }
    }
}

/// The result's line for a repair that stopped; the cause itself is in the log.
fn repair_problem(code: u16, error: Option<&ImageError>) -> Problem {
    use eden_store::StoreError::{Network, Unavailable};
    let message = match error {
        _ if code == code::WRITER_TAKEN => {
            "Nothing was repaired: another program is writing Eden's data. Close it and try again."
        }
        Some(ImageError::NoAnnouncement { .. }) => {
            "Nothing was repaired: Eden could not reach the game's servers. \
             Repairing needs an internet connection."
        }
        Some(
            ImageError::DependFetch {
                error: Network { .. } | Unavailable { .. },
                ..
            }
            | ImageError::Provisioning {
                error: Network { .. } | Unavailable { .. },
                ..
            },
        ) => {
            "The connection to the game's servers was lost. Repairing needs an internet \
             connection; try again."
        }
        _ => "Repairing failed. The log has the details; try again.",
    };
    Problem {
        code,
        message: message.to_owned(),
    }
}

/// The coded line for a fill that stopped.
fn problem_of(error: &ImageError) -> Problem {
    if let ImageError::Setup { error: store } = error
        && store.writer_taken()
    {
        return Problem {
            code: code::WRITER_TAKEN,
            message: "Another program is writing Eden's data. Close it and press Download again."
                .to_owned(),
        };
    }
    Problem {
        code: code::SESSION_ERROR,
        message: format!(
            "Downloading the game data stopped: {}. Download again continues where it stopped.",
            chain_text(error)
        ),
    }
}

/// An error and its sources, `a: b: c`.
pub(super) fn chain_text(error: &dyn std::error::Error) -> String {
    let mut out = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        out.push_str(": ");
        out.push_str(&cause.to_string());
        source = cause.source();
    }
    out
}

/// The container at `container` joined to the file service with the session's
/// `permit` (`eden_store::bootstrap_live`); `keep` (the caller's runtime the
/// transport is bound to) is dropped only after the chain closes. Call it
/// inside that runtime.
///
/// # Errors
///
/// The coded line: `4502` when another program holds the writer, else
/// `5109`.
pub fn open_live(
    container: &Path,
    permit: &LiveDial,
    keep: Box<dyn Send>,
) -> Result<Box<dyn FillChain>, Problem> {
    match Announcing::open_live(Some(container), permit) {
        Ok(chain) => Ok(Box::new(Kept { chain, keep })),
        Err(error) => Err(problem_of(&ImageError::Setup { error })),
    }
}

/// A chain and what must outlive it.
struct Kept {
    chain: Announcing,
    keep: Box<dyn Send>,
}

impl FillChain for Kept {
    fn server_ids(
        &self,
        timeout: std::time::Duration,
    ) -> Result<eden_store::ServerIds, eden_store::StoreError> {
        self.chain.server_ids(timeout)
    }

    fn source(&self) -> &std::sync::Arc<dyn eden_store::AssetSource> {
        self.chain.source()
    }

    fn record_announcement(
        &self,
        ids: eden_store::ServerIds,
    ) -> Result<(), eden_store::StoreError> {
        self.chain.record_announcement(ids)
    }

    fn record_download(
        &self,
        state: eden_store::DownloadState,
    ) -> Result<(), eden_store::StoreError> {
        self.chain.record_download(state)
    }

    fn distrust(&self, ids: &[eden_core::AssetId]) {
        self.chain.distrust(ids);
    }

    fn replace(
        &self,
        id: eden_core::AssetId,
        bytes: Arc<[u8]>,
    ) -> Result<(), eden_store::StoreError> {
        self.chain.replace(id, bytes)
    }

    fn checkpoint(&self) -> Result<(), eden_store::StoreError> {
        self.chain.checkpoint()
    }

    fn wire_bytes(&self) -> u64 {
        self.chain.wire_bytes()
    }

    fn throughput(&self) -> Option<eden_store::net::Throughput> {
        self.chain.throughput()
    }

    fn container_bytes(&self) -> Option<u64> {
        self.chain.container_bytes()
    }

    fn close(self: Box<Self>) -> Result<(), eden_store::StoreError> {
        let Self { chain, keep } = *self;
        let closed = Box::new(chain).close();
        drop(keep);
        closed
    }
}

/// The live writer chain storing through a
/// [`ServiceForm`], which learns the announced dependency table when the
/// chain records it (a map's bloat reads its models by baseId, converted).
pub(crate) struct Announcing {
    chain: eden_store::Provisioning,
    form: Arc<ServiceForm>,
}

impl Announcing {
    /// [`eden_store::bootstrap_live_storing`] with a new [`ServiceForm`].
    pub(crate) fn open_live(
        container: Option<&Path>,
        permit: &LiveDial,
    ) -> Result<Self, eden_store::StoreError> {
        let form = Arc::new(ServiceForm::default());
        let stored: Arc<dyn eden_store::StoredFormOf> = Arc::<ServiceForm>::clone(&form);
        let chain = eden_store::bootstrap_live_storing(container, permit, Some(stored))?;
        form.reads_through(chain.source());
        Ok(Self { chain, form })
    }
}

impl FillChain for Announcing {
    fn server_ids(
        &self,
        timeout: std::time::Duration,
    ) -> Result<eden_store::ServerIds, eden_store::StoreError> {
        self.chain.server_ids(timeout)
    }

    fn source(&self) -> &Arc<dyn eden_store::AssetSource> {
        self.chain.source()
    }

    fn record_announcement(
        &self,
        ids: eden_store::ServerIds,
    ) -> Result<(), eden_store::StoreError> {
        self.form.announced(ids.depend_table_id, ids.latest_exe_id);
        self.chain.record_announcement(ids)
    }

    fn record_download(
        &self,
        state: eden_store::DownloadState,
    ) -> Result<(), eden_store::StoreError> {
        self.chain.record_download(state)
    }

    fn distrust(&self, ids: &[eden_core::AssetId]) {
        self.chain.distrust(ids);
    }

    fn replace(
        &self,
        id: eden_core::AssetId,
        bytes: Arc<[u8]>,
    ) -> Result<(), eden_store::StoreError> {
        self.chain.replace(id, bytes)
    }

    fn checkpoint(&self) -> Result<(), eden_store::StoreError> {
        self.chain.checkpoint()
    }

    fn wire_bytes(&self) -> u64 {
        self.chain.wire_bytes()
    }

    fn throughput(&self) -> Option<eden_store::net::Throughput> {
        Some(self.chain.throughput())
    }

    fn container_bytes(&self) -> Option<u64> {
        self.chain.container_bytes()
    }

    fn close(self: Box<Self>) -> Result<(), eden_store::StoreError> {
        self.chain.close()
    }
}

/// The client's download write (`eden_assets::service_form`): each served file
/// is stored in the form the client stores, made once here; readers never
/// bloat. Eden's container keeps one payload per id, so:
///
/// | the client stores | Eden stores |
/// |---|---|
/// | a texture's bloat **replacing** stream 0 | that bloat |
/// | a map's stream 0 + its bloat as stream 1 | the bloat (stage 2): the map loaders read it |
/// | a model's stream 0 + its bloat as stream 2 | stream 0 as served (assumed: a map's bloat reads its prop models' download form; the model readers expand it, `geometry::fetch_runtime_form`) |
/// | the file as served | as served |
///
/// A file the client would discard (its bloat failed) is discarded.
#[derive(Debug, Default)]
pub struct ServiceForm {
    /// The announced dependency table and executable ([`Self::announced`]).
    announced: std::sync::OnceLock<(u32, u32)>,
    /// The table's baseId -> fileId conversions, read on the first map.
    conversions: std::sync::OnceLock<Vec<(u32, u32)>>,
    /// The zone scatter's tables, from the announced executable, read on the
    /// first map (a session with no archive has no other copy).
    foliage: std::sync::OnceLock<Option<eden_foliage::FoliageTables>>,
    /// The writer chain a map's models are read through
    /// ([`Self::reads_through`]): the container first, so a model already
    /// held is read locally and one fetched is kept, as the client bloats from
    /// its own archive. Weak: the chain holds this form.
    chain: std::sync::OnceLock<std::sync::Weak<dyn eden_store::AssetSource>>,
}

impl ServiceForm {
    /// The service announced dependency table `table` and executable `exe`:
    /// a map's bloat reads its models by baseId, converted through the table,
    /// as the client's archive (keyed by baseId) holds them, and places its
    /// zone scatter with the executable's tables, as the client's own do.
    pub fn announced(&self, table: u32, exe: u32) {
        let _first = self.announced.set((table, exe));
    }

    /// A map's models are read through `chain`, the writer chain this form
    /// stores for (else straight from the service).
    pub fn reads_through(&self, chain: &Arc<dyn eden_store::AssetSource>) {
        let _first = self.chain.set(Arc::downgrade(chain));
    }

    /// The zone scatter's tables: the announced executable's (read through
    /// `upstream` once), else an installed client's.
    fn foliage(
        &self,
        upstream: &dyn eden_store::AssetSource,
    ) -> Option<&eden_foliage::FoliageTables> {
        // Only a read executable's answer is kept: a failed fetch is asked
        // again by the next map.
        if self.foliage.get().is_none()
            && let Some(&(_, exe)) = self.announced.get()
        {
            match crate::geometry::fetch(upstream, exe) {
                Ok(bytes) => {
                    let found = eden_foliage::FoliageTables::find(&bytes);
                    if found.is_none() {
                        tracing::warn!(exe, "no foliage tables in the announced executable");
                    }
                    let _first = self.foliage.set(found);
                }
                Err(error) => {
                    tracing::warn!(exe, %error, "announced executable not read yet");
                }
            }
        }
        self.foliage
            .get()
            .and_then(Option::as_ref)
            .or_else(|| crate::map_content::foliage::installed_tables(None))
    }

    /// The file a map's model `base` is read as: converted through the
    /// announced table (read through `upstream` once), else itself.
    fn model_file(&self, base: u32, upstream: &dyn eden_store::AssetSource) -> u32 {
        let Some(&(table, _)) = self.announced.get() else {
            return base;
        };
        // Only a fetched table is kept: a failed fetch is asked again by the
        // next map, not cached as "no conversions" for the session.
        let conversions = match self.conversions.get() {
            Some(conversions) => conversions,
            None => match crate::geometry::fetch(upstream, table) {
                Ok(bytes) => self.conversions.get_or_init(|| {
                    eden_store::depend::conversions(&bytes).unwrap_or_else(|error| {
                        tracing::warn!(table, %error, "no table: map models read as their baseId");
                        Vec::new()
                    })
                }),
                Err(error) => {
                    tracing::warn!(table, %error, "table not read yet: models read as their baseId");
                    return base;
                }
            },
        };
        conversions
            .binary_search_by_key(&base, |&(b, _)| b)
            .ok()
            .and_then(|at| conversions.get(at))
            .map_or(base, |&(_, file)| file)
    }
}

/// The `ffna` type bytes of a model (private in `eden_assets::service_form` as
/// `RIFF_MODELS`, the two change together).
const MODEL_CONTAINER_TYPES: [u8; 2] = [2, 5];

impl eden_store::StoredFormOf for ServiceForm {
    /// Only a map's bloat reads other files (its models); everything else is
    /// made where it is fetched.
    fn is_quick(&self, served: &[u8]) -> bool {
        eden_assets::map::MapChunks::parse(served)
            .ok()
            .is_none_or(|c| c.container_type != eden_assets::map::bloat::MAP_CONTAINER_TYPE)
    }

    fn stored(
        &self,
        _id: eden_core::AssetId,
        served: &[u8],
        upstream: &dyn eden_store::AssetSource,
    ) -> Result<Option<Vec<u8>>, String> {
        use eden_assets::service_form::{StoredForm, bloat_service_form};
        let container_type = eden_assets::map::MapChunks::parse(served)
            .ok()
            .map(|c| c.container_type);
        let is_map = container_type == Some(eden_assets::map::bloat::MAP_CONTAINER_TYPE);
        // A model is stored as served (the table above), so its bloat is not
        // run: a refusal must not discard a file Eden keeps unbloated (the
        // model bloat of file 0x2064 refuses, `Cloth(ZeroRecordCount)`).
        if container_type.is_some_and(|t| MODEL_CONTAINER_TYPES.contains(&t)) {
            return Ok(None);
        }
        // A map's prop and zone models, in their download form, from the
        // service (the client reads its archive; one fetch more per model).
        let chain = self.chain.get().and_then(std::sync::Weak::upgrade);
        let models_from: &dyn eden_store::AssetSource = chain.as_deref().unwrap_or(upstream);
        let foliage = if is_map { self.foliage(upstream) } else { None };
        // A map's bloat asks for its models one at a time; each is a round
        // trip when not held. A first pass with none notes which, the chain
        // fetches them together, and the bloat then reads them from memory.
        let held = if is_map {
            let mut wanted = Vec::new();
            let _first = bloat_service_form(
                served,
                &mut |model| {
                    wanted.push(self.model_file(model, upstream));
                    None
                },
                foliage,
            );
            fetch_together(models_from, wanted)
        } else {
            std::collections::HashMap::new()
        };
        // A model that did not fetch, or that the service does not have,
        // discards the map: stored without it, its collision would be missing
        // for good, and the client stops that map's bloat at a missing model.
        let mut failed: Option<String> = None;
        let mut models = |model: u32| {
            let file = self.model_file(model, upstream);
            held.get(&file)
                .cloned()
                .or_else(|| match crate::geometry::fetch(models_from, file) {
                    Ok(bytes) => Some(bytes),
                    Err(error @ eden_store::StoreError::NotFound { .. }) => {
                        failed.get_or_insert_with(|| {
                            format!("a model of the map is not served ({error}); not stored")
                        });
                        None
                    }
                    Err(error) => {
                        failed.get_or_insert_with(|| {
                            format!("a model of the map did not fetch ({error}); not stored")
                        });
                        None
                    }
                })
                .map(|bytes| eden_assets::map::bloat::ModelCollision::from_download_form(&bytes))
        };
        let made = bloat_service_form(served, &mut models, foliage);
        if let Some(reason) = failed {
            return Err(reason);
        }
        match made {
            Ok(StoredForm::Replace(bytes)) => Ok(Some(bytes)),
            Ok(StoredForm::Beside { bytes, .. }) if is_map => Ok(Some(bytes)),
            Ok(StoredForm::Beside { .. } | StoredForm::Unchanged) => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }
}

/// `files` through `source` together (its `fetch_many`: concurrently), by
/// file id; one that fails is left out.
fn fetch_together(
    source: &dyn eden_store::AssetSource,
    mut files: Vec<u32>,
) -> std::collections::HashMap<u32, Arc<[u8]>> {
    files.sort_unstable();
    files.dedup();
    let ids: Vec<eden_core::AssetId> = files
        .iter()
        .map(|&f| eden_core::AssetId::from_raw(u64::from(f)))
        .collect();
    let (tx, rx) = std::sync::mpsc::sync_channel(ids.len().max(1));
    eden_store::block_on(source.fetch_many(ids, tx));
    rx.try_iter()
        .filter_map(|c| Some((u32::try_from(c.id.raw()).ok()?, c.result.ok()?.bytes)))
        .collect()
}

/// **Play while it
/// downloads**. The session's writer chain over the container, the
/// announcement recorded (provisioning record, origin `service-stream0`),
/// and the container served on demand ([`eden_store::serve_on_demand`]):
/// every reader with no archive fetches a missing file when it first needs
/// it and the container keeps it, as the client's own streaming does.
/// Dropping it stops serving and closes the container cleanly.
pub struct OnDemandSession {
    /// The whole download, running while the session
    /// plays, over the same writer.
    fill: Option<DownloadJob>,
    serving: Option<eden_store::OnDemand>,
    chain: Option<Arc<Shared>>,
    /// The on-demand readers' fetches.
    readers: Arc<ReaderTrack>,
}

/// The session's one writer chain, shared by the on-demand readers and the
/// background fill ([`OnDemandSession::fill_in_background`]), and whether the
/// fill found every file accounted for ([`served_whole`]).
struct Shared(Box<dyn FillChain + Sync>, AtomicBool);

impl std::fmt::Debug for OnDemandSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OnDemandSession")
            .field("serving", &self.serving.is_some())
            .field("filling", &self.fill.is_some())
            .finish_non_exhaustive()
    }
}

impl OnDemandSession {
    /// The container at `container` (else the resolved one) joined to the
    /// file service with the session's `permit`; call it inside the runtime the
    /// session keeps (the transport binds to it).
    ///
    /// # Errors
    ///
    /// The coded line: `4502` when another program holds the writer, else
    /// `5109` (no announcement, no table).
    pub fn open_live(container: Option<&Path>, permit: &LiveDial) -> Result<Self, Problem> {
        let chain = Announcing::open_live(container, permit)
            .map_err(|error| problem_of(&ImageError::Setup { error }))?;
        Self::serve(Box::new(chain), container)
    }

    /// Serves the container at `container` on demand through `chain` (the
    /// writer chain): the announcement taken and recorded, the table read.
    ///
    /// # Errors
    ///
    /// `5109` when there is no announcement or no table; the chain is closed.
    pub fn serve(
        chain: Box<dyn FillChain + Sync>,
        container: Option<&Path>,
    ) -> Result<Self, Problem> {
        let readers = Arc::new(ReaderTrack::default());
        let started = (|| {
            let ids = chain.server_ids(crate::image::ANNOUNCE_TIMEOUT)?;
            chain.record_announcement(ids)?;
            let tracked: Arc<dyn eden_store::AssetSource> = Arc::new(Tracked {
                inner: Arc::clone(chain.source()),
                track: Arc::clone(&readers),
            });
            eden_store::serve_on_demand(
                container,
                eden_core::AssetId::from_raw(u64::from(ids.depend_table_id)),
                tracked,
            )
        })();
        match started {
            Ok(serving) => {
                let chain = Arc::new(Shared(chain, AtomicBool::new(false)));
                if let Ok(mut held) = READERS.lock() {
                    *held = Some((Arc::downgrade(&readers), Arc::downgrade(&chain)));
                }
                Ok(Self {
                    fill: None,
                    serving: Some(serving),
                    chain: Some(chain),
                    readers,
                })
            }
            Err(error) => {
                if let Err(closed) = chain.close() {
                    tracing::warn!(error = %closed, "could not close the container cleanly");
                }
                Err(Problem {
                    code: code::SESSION_ERROR,
                    message: format!(
                        "Eden could not read the game data from the file service: {}.",
                        chain_text(&error)
                    ),
                })
            }
        }
    }

    /// The announced game program in the container, fetched now when it is not there (a
    /// download cut before its first file), so the session's readers find it. `false` when it
    /// could not be had (the caller's refusal says so).
    pub fn ensure_exe(&self) -> bool {
        let Some(chain) = self.chain.as_ref() else {
            return false;
        };
        let id = match chain.0.server_ids(crate::image::ANNOUNCE_TIMEOUT) {
            Ok(ids) => ids.latest_exe(),
            Err(error) => {
                tracing::warn!(%error, "no announcement for the game program");
                None
            }
        };
        let Some(id) = id else {
            return false;
        };
        let source = chain.0.source();
        if source.probe(id) == eden_store::Presence::Present {
            return true;
        }
        match eden_store::block_on(source.fetch(eden_store::FetchRequest::one_off(id))) {
            Ok(_) => true,
            Err(error) => {
                tracing::warn!(%error, "the announced game program did not fetch");
                false
            }
        }
    }

    /// **play while it downloads** - starts the whole
    /// download (`image::fill`, the client's `-image` survey and fetch) on
    /// its own thread over the session's one writer. What the session already
    /// fetched is held and skipped; what the fill fetches the session reads
    /// from the container. Ends when the session does (paused, resumable).
    pub fn fill_in_background(&mut self) {
        let Some(chain) = self.chain.as_ref().map(Arc::clone) else {
            return;
        };
        let running = Arc::new(AtomicBool::new(false));
        if let Ok(mut feed) = BACKGROUND.lock() {
            *feed = Some((Arc::downgrade(&chain), Arc::clone(&running)));
        }
        // A dropped connection does not end it: each failed run is followed by
        // another (`retry_delay`), until the session pauses it.
        self.fill = Some(DownloadJob::start_retrying(
            Box::new(move || {
                running.store(true, Ordering::Relaxed);
                let fill: Box<dyn FillChain> =
                    Box::new(SharedFill(Arc::clone(&chain), Arc::clone(&running)));
                Ok(fill)
            }),
            retry_delay,
        ));
    }
}

/// The process's background fill, as the
/// client's one downloader, which the net status reads for
/// its download icon and tip: the session's writer (its running wire bytes)
/// and whether the fill still runs. Set by
/// [`OnDemandSession::fill_in_background`], cleared when the session drops.
type Background = Option<(Weak<Shared>, Arc<AtomicBool>)>;
static BACKGROUND: Mutex<Background> = Mutex::new(None);

/// The background fill's feed for the in-game download icon
/// (`eden_client::qol::net_status::DownloadWatch`): a request is
/// outstanding while the fill runs, the bytes are the session's wire bytes
/// (the on-demand reads' and the fill's). `None` with no background fill
/// (the client's "no downloader").
#[must_use]
pub fn background_feed() -> Option<crate::qol::net_status::DownloadFeed> {
    let feed = BACKGROUND.lock().ok()?;
    let (chain, running) = feed.as_ref()?;
    let chain = chain.upgrade()?;
    Some(crate::qol::net_status::DownloadFeed {
        outstanding: running.load(Ordering::Relaxed),
        bytes: chain.0.wire_bytes(),
    })
}

/// Whether the served container is whole: `Some(false)` while files may still
/// be fetched when first needed, also until the fill has looked through them.
/// `None` with no on-demand session.
#[must_use]
pub fn served_whole() -> Option<bool> {
    let held = READERS.lock().ok()?;
    let (_, chain) = held.as_ref()?;
    Some(chain.upgrade()?.1.load(Ordering::Relaxed))
}

/// The on-demand readers' fetches (the map load's
/// among them), counted where the session hands its chain to
/// `eden_store::serve_on_demand`. A fetch still running after
/// [`READER_WAIT`] is waiting on the file service: a container hit answers
/// in well under that.
#[derive(Debug, Default)]
struct ReaderTrack {
    next: std::sync::atomic::AtomicU64,
    /// The fetches running: their number and start.
    running: Mutex<Vec<(u64, std::time::Instant)>>,
    /// Fetches answered by the file service.
    fetched: std::sync::atomic::AtomicU64,
}

/// How long a reader's fetch runs before it counts as waiting on the file
/// service (assumed: the loading screen's own 100 ms update gate).
pub const READER_WAIT: std::time::Duration = std::time::Duration::from_millis(100);

impl ReaderTrack {
    fn start(&self) -> u64 {
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut running) = self.running.lock() {
            running.push((number, std::time::Instant::now()));
        }
        number
    }

    fn end(&self, number: u64, from_service: bool) {
        if let Ok(mut running) = self.running.lock() {
            running.retain(|(n, _)| *n != number);
        }
        if from_service {
            self.fetched.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn waiting(&self, now: std::time::Instant) -> u32 {
        self.running.lock().map_or(0, |running| {
            let long = running
                .iter()
                .filter(|(_, at)| now.duration_since(*at) >= READER_WAIT)
                .count();
            u32::try_from(long).unwrap_or(u32::MAX)
        })
    }
}

/// The session's chain as the readers get it: every fetch counted on
/// [`ReaderTrack`].
#[derive(Debug)]
struct Tracked {
    inner: Arc<dyn eden_store::AssetSource>,
    track: Arc<ReaderTrack>,
}

impl eden_store::AssetSource for Tracked {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn fetch(
        &self,
        req: eden_store::FetchRequest,
    ) -> eden_store::BoxFuture<'_, Result<eden_store::Asset, eden_store::StoreError>> {
        Box::pin(async move {
            let number = self.track.start();
            // A reader waits on it: ahead of the background fill's waiting ids.
            let got = self.inner.fetch(req.urgently()).await;
            let from_service = got
                .as_ref()
                .is_ok_and(|a| matches!(a.provenance, eden_store::Provenance::Network { .. }));
            self.track.end(number, from_service);
            got
        })
    }

    fn fetch_stream(
        &self,
        id: eden_core::AssetId,
        stream: u16,
    ) -> eden_store::BoxFuture<'_, Result<eden_store::Asset, eden_store::StoreError>> {
        self.inner.fetch_stream(id, stream)
    }

    fn probe(&self, id: eden_core::AssetId) -> eden_store::Presence {
        self.inner.probe(id)
    }

    fn fetch_many(
        &self,
        ids: Vec<eden_core::AssetId>,
        out: std::sync::mpsc::SyncSender<eden_store::Completion>,
    ) -> eden_store::BoxFuture<'_, ()> {
        self.inner.fetch_many(ids, out)
    }
}

/// The served session's readers and writer, for [`reader_wait`]. Set by
/// [`OnDemandSession::serve`], cleared when the session drops.
type Readers = Option<(Weak<ReaderTrack>, Weak<Shared>)>;
static READERS: Mutex<Readers> = Mutex::new(None);

/// One reading of the readers' wait.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReaderWait {
    /// Reader fetches running past [`READER_WAIT`]: the file service has not
    /// answered them yet.
    pub waiting: u32,
    /// Reader fetches the file service answered so far (running count).
    pub fetched: u64,
    /// The session's bytes off the wire so far (running count).
    pub wire_bytes: u64,
}

/// The served session's reader wait; `None` with no on-demand session (an
/// archive or a complete container answers every read at once).
#[must_use]
pub fn reader_wait() -> Option<ReaderWait> {
    let held = READERS.lock().ok()?;
    let (track, chain) = held.as_ref()?;
    let track = track.upgrade()?;
    let chain = chain.upgrade()?;
    Some(ReaderWait {
        waiting: track.waiting(std::time::Instant::now()),
        fetched: track.fetched.load(Ordering::Relaxed),
        wire_bytes: chain.0.wire_bytes(),
    })
}

impl Drop for OnDemandSession {
    /// Pauses and joins the fill, stops serving, then closes the container
    /// (a clean close) once nothing else holds it.
    fn drop(&mut self) {
        drop(self.fill.take());
        // Cleared under its lock before the unwrap below, so a feed read
        // holds no second strong count of the chain then.
        if let Ok(mut feed) = BACKGROUND.lock() {
            let ours = feed.as_ref().is_some_and(|(chain, _)| {
                self.chain
                    .as_ref()
                    .is_some_and(|mine| std::ptr::eq(chain.as_ptr(), Arc::as_ptr(mine)))
            });
            if ours {
                *feed = None;
            }
        }
        if let Ok(mut held) = READERS.lock()
            && held
                .as_ref()
                .is_some_and(|(track, _)| std::ptr::eq(track.as_ptr(), Arc::as_ptr(&self.readers)))
        {
            *held = None;
        }
        drop(self.serving.take());
        let Some(chain) = self.chain.take() else {
            return;
        };
        let Ok(Shared(chain, _)) = Arc::try_unwrap(chain) else {
            tracing::warn!("the container is still held; not closed");
            return;
        };
        if let Err(error) = chain.close() {
            tracing::warn!(%error, "could not close the container cleanly after the session");
        }
    }
}

/// The fill's view of the session's writer: every call goes through, but
/// its `close` only checkpoints (the session closes the container). Its
/// flag is the [`background_feed`]'s "outstanding": cleared when the fill
/// lets it go (finished, paused or failed).
struct SharedFill(Arc<Shared>, Arc<AtomicBool>);

impl Drop for SharedFill {
    fn drop(&mut self) {
        self.1.store(false, Ordering::Relaxed);
    }
}

impl FillChain for SharedFill {
    fn server_ids(
        &self,
        timeout: std::time::Duration,
    ) -> Result<eden_store::ServerIds, eden_store::StoreError> {
        self.0.0.server_ids(timeout)
    }

    fn source(&self) -> &Arc<dyn eden_store::AssetSource> {
        self.0.0.source()
    }

    fn record_announcement(
        &self,
        ids: eden_store::ServerIds,
    ) -> Result<(), eden_store::StoreError> {
        self.0.0.record_announcement(ids)
    }

    fn record_download(
        &self,
        state: eden_store::DownloadState,
    ) -> Result<(), eden_store::StoreError> {
        let whole = matches!(state, eden_store::DownloadState::Complete);
        self.0.1.store(whole, Ordering::Relaxed);
        self.0.0.record_download(state)
    }

    fn distrust(&self, ids: &[eden_core::AssetId]) {
        self.0.0.distrust(ids);
    }

    fn replace(
        &self,
        id: eden_core::AssetId,
        bytes: Arc<[u8]>,
    ) -> Result<(), eden_store::StoreError> {
        self.0.0.replace(id, bytes)
    }

    fn checkpoint(&self) -> Result<(), eden_store::StoreError> {
        self.0.0.checkpoint()
    }

    fn wire_bytes(&self) -> u64 {
        self.0.0.wire_bytes()
    }

    fn throughput(&self) -> Option<eden_store::net::Throughput> {
        self.0.0.throughput()
    }

    fn container_bytes(&self) -> Option<u64> {
        self.0.0.container_bytes()
    }

    fn close(self: Box<Self>) -> Result<(), eden_store::StoreError> {
        self.0.0.checkpoint()
    }
}

/// `EDEN-5106` when `free` (the volume's free bytes, when measured) is below
/// what a full container still needs beside what `container` already holds.
#[must_use]
pub fn space_problem(container: &Path, free: Option<u64>) -> Option<Problem> {
    let free = free?;
    let need = FULL_IMAGE_BYTES.saturating_sub(held_bytes(container));
    (free < need).then(|| {
        let drive = container
            .ancestors()
            .filter(|a| !a.as_os_str().is_empty())
            .last()
            .unwrap_or(container);
        Problem {
            code: code::NO_SPACE,
            message: format!(
                "Needs {}, {} free on {}.",
                human_bytes(need),
                human_bytes(free),
                drive.display()
            ),
        }
    })
}

/// How often [`ByteMeter`] measures the container while a download runs.
pub const METER_EVERY: Duration = Duration::from_millis(500);

/// The download speed is the average over this long.
pub const SPEED_OVER: Duration = Duration::from_secs(5);

/// The shortest time a speed is told from.
const SPEED_FROM: Duration = Duration::from_secs(1);

/// The download's progress in bytes: the container's size on disk against a full
/// container's ([`FULL_IMAGE_BYTES`]). The dependency table names ids only, no sizes, so
/// the whole is that one measurement; a count of files held the percent near 0 through
/// the large ones.
#[derive(Debug)]
pub struct ByteMeter {
    container: PathBuf,
    /// The total is known: the survey is over.
    counting: bool,
    /// When the container was last measured.
    measured: Option<Instant>,
    /// The measurements of the last [`SPEED_OVER`], oldest first.
    recent: VecDeque<(Instant, u64)>,
}

impl ByteMeter {
    /// A meter over the download into `container`.
    #[must_use]
    pub fn new(container: &Path) -> Self {
        Self {
            container: container.to_path_buf(),
            counting: false,
            measured: None,
            recent: VecDeque::new(),
        }
    }

    /// Bytes per second the container grew by over the last [`SPEED_OVER`], `held` at `now`
    /// included; `None` before [`SPEED_FROM`] has been measured.
    fn speed(&mut self, now: Instant, held: u64) -> Option<u64> {
        self.recent.push_back((now, held));
        while self
            .recent
            .front()
            .is_some_and(|(t, _)| now.saturating_duration_since(*t) > SPEED_OVER)
        {
            self.recent.pop_front();
        }
        let (since, before) = *self.recent.front()?;
        let span = now.saturating_duration_since(since);
        if span < SPEED_FROM {
            return None;
        }
        let grown = u128::from(held.saturating_sub(before));
        let rate = grown.saturating_mul(1000).checked_div(span.as_millis())?;
        u64::try_from(rate).ok()
    }

    /// The machine's events for one poll's `updates` at `now`: the survey as
    /// `Progress { done: 0, total: 0 }`; once the total is known, the container's bytes at
    /// most every [`METER_EVERY`] (polls between send nothing), with the speed once there is
    /// one; the outcome last.
    pub fn events(&mut self, updates: &[DownloadUpdate], now: Instant) -> Vec<Event> {
        let mut out = Vec::new();
        let mut outcome = None;
        for update in updates {
            match update {
                DownloadUpdate::Status(s) if s.total.is_some() => self.counting = true,
                DownloadUpdate::Status(_) => {
                    self.counting = false;
                    self.recent.clear();
                    out.push(Event::Progress { done: 0, total: 0 });
                }
                DownloadUpdate::Finished(_) => outcome = update.event(),
            }
        }
        let due = self
            .measured
            .is_none_or(|t| now.saturating_duration_since(t) >= METER_EVERY);
        if self.counting && outcome.is_none() && due {
            self.measured = Some(now);
            let held = held_bytes(&self.container);
            out.push(bytes_event(held));
            out.extend(self.speed(now, held).map(Event::Speed));
        }
        out.extend(outcome);
        out
    }
}

/// `held` bytes of a full container as the machine's progress; short of the whole until
/// the download says it is done.
#[must_use]
pub fn bytes_event(held: u64) -> Event {
    Event::Progress {
        done: held.min(FULL_IMAGE_BYTES.saturating_sub(1)),
        total: FULL_IMAGE_BYTES,
    }
}

/// Bytes under `dir` (none when it is not there).
fn held_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => held_bytes(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .fold(0, u64::saturating_add)
}

/// Whether the container's full download stopped before the end, from the download's own
/// record ([`unfinished`]).
#[must_use]
pub fn download_unfinished(container: &Path, origin: Origin) -> bool {
    unfinished(eden_store::recorded_download(container), origin)
}

/// The rule: the download's record says unfinished; with no record, a container the
/// download alone filled (written before the record existed) is taken as unfinished, so its
/// resume (which skips what is held) is offered once and then records the end.
#[must_use]
pub fn unfinished(recorded: Option<eden_store::DownloadState>, origin: Origin) -> bool {
    match recorded {
        Some(state) => state == eden_store::DownloadState::Incomplete,
        None => origin == Origin::ServiceStream0,
    }
}

/// The origin the container records; `Unknown` when it
/// records none.
#[must_use]
pub fn recorded_origin(container: &Path) -> Origin {
    match eden_store::recorded_origin(container) {
        Some(eden_store::DataOrigin::ServiceStream0) => Origin::ServiceStream0,
        Some(eden_store::DataOrigin::IngestHead) => Origin::IngestHead,
        Some(eden_store::DataOrigin::Mixed) => Origin::Mixed,
        None => Origin::Unknown,
    }
}
