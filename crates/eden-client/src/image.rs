//! `-image`: the bootstrap machine run to completion, then terminate.
//!
//! # What `-image` is
//!
//! It forces the download of all known updates. The game cannot run with it;
//! it updates the archive, and the resulting file can be copied to other
//! machines. Up to 4 GB of data.
//!
//! `-image` cannot run the game because it is **the bootstrap machine with no
//! session machine behind it**. Eden has a bootstrap machine — *do I have
//! the right executable, tables and files?*, which runs once and terminates —
//! and a cyclic session machine, with a process restart the only path from the
//! second back into the first. `-image` is the first place in Eden's code where
//! that split is visible rather than argued.
//!
//! # Why this mode has to exist at all
//!
//! Not convenience, and worth stating because someone will otherwise ask why
//! on-demand fetching is not enough. `-image` enumerates every id in the
//! dependency table. **Ordinary play never does that**, so a
//! normally-played client fetches only what it happens to need and can never converge
//! on a complete archive no matter how long it runs. Not slower: unreachable.
//!
//! # The two phases, and why the total is not knowable up front
//!
//! The `Surveying` phase is genuinely two steps here, because
//! **there is no manifest**: the service refuses `manifestId`. What happens
//! instead:
//!
//! ```text
//! connect -> the service announces {latestExeId, dependTableId, manifestId}
//!          -> fetch the dependency table, like any other file
//!          -> parse it: every distinct id it names is the work
//!          -> download
//! ```
//!
//! So the real total is unknown until **one specific, identifiable file
//! lands**. That is better than merely "unknown up front": there is a definite
//! moment at which a real denominator appears, and [`Progress`] is built
//! around it — no percentage before, a real one after. A bar bound to the seed
//! list would read 100% early and then keep going, which is worse
//! than no bar.
//!
//! # Resumability is a functional requirement, not a quality
//!
//! Requirement: **a run interrupted at any point must resume.** At
//! ~3 MB/s a full image is tens of minutes to over an hour,
//! so interruption is expected rather than exceptional. Three mechanisms, and
//! the first is what makes the rest cheap:
//!
//! 1. `eden_store::bootstrap` puts the local container **first** in the chain,
//!    so an asset already committed is served from disk and never re-fetched.
//! 2. [`fetch_all`] asks [`AssetSource::probe`] before every fetch and
//!    **skips** what the container holds — an in-memory index lookup, so a
//!    resumed run reaches its first new asset in milliseconds.
//! 3. `WriteThroughSource` commits each asset durably **before** it returns,
//!    so the resume point is *the last asset that completed*, not the last
//!    checkpoint. A hard kill loses no completed asset.
//!
//! [`Cancel`] adds the graceful case on top: a Ctrl-C stops the loop between
//! assets and still runs the checkpoint, so the next open replays a short log
//! instead of a long one. **The checkpoint is an optimisation, not the
//! durability** — that distinction is why a `kill -9` is also safe.
//!
//! **What the skip does not check, stated because it is the cost of being
//! fast.** `probe` consults the container's in-memory index, not the payload.
//! An entry whose bytes are corrupt is therefore *skipped*, not repaired —
//! resumption trusts the index. That is not a hole in the durability: the
//! container verifies its own XXH3 checksums on `read`, so corruption
//! surfaces the moment the asset is used, which is where a repair would have
//! to happen anyway. It does mean **a resumed run is not a verification
//! pass**, and nothing here should be described as one.
//!
//! # Known gap: there is a file denominator and no byte denominator
//!
//! [`Progress`] can count assets and cannot say *"1.2 of
//! 3.8 GB"*, and a user watching an hour-long download would rather have the
//! second.
//!
//! A byte total is derivable: the service can report **per-file sizes**, and
//! summing those over the survey would give it at the same moment the file
//! total arrives. **What it costs:** a wire message `eden-network`'s `wire`
//! module does not implement. That is the whole reason it is absent.
//!
//! # Progress goes to stderr, and the log keeps the record
//!
//! Progress is addressed to the person watching the terminal, so it is written
//! to **stderr directly**. Routing it through `tracing` would make it vanish:
//! `tracing_subscriber::fmt::init` builds an `EnvFilter` that defaults to
//! `ERROR` when `RUST_LOG` is unset, so an `info!` progress line prints
//! nothing on a default run.
//!
//! # Errors, and the one thing that is not an error
//!
//! Every failure is terminal: an `-image` run has no degraded mode, because
//! extraction failing stops the run. There is no partial success — a
//! run that fetched 900 of 1000 assets reports the failure, because the
//! container it leaves behind is not the artefact the user asked to copy to
//! another machine. What it *does* leave behind is resumable, which is a
//! different claim: the 900 are durable and the next run starts at 901.
//!
//! An **interruption is not a failure**. It returns `Ok` with
//! [`ImageReport::complete`] false, because the user asked for it and the
//! archive is exactly as usable as the run got.

use std::fmt::Write as _;
use std::io::{IsTerminal, Write as _};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use eden_core::AssetId;
use eden_store::{AssetSource, FetchRequest, Presence, StoreError, block_on};

use crate::session::flow::LiveDial;

/// How long to wait for the file service to announce its ids.
///
/// **Deliberately not the portal's 10 s / 60 s**, which were set for the
/// portal, whose exchanges are small. This one covers a connect, a DNS lookup
/// and a handshake against up to twelve hosts in rotation, with the driver's
/// own stall budget underneath it — a portal-shaped timeout here would fail
/// runs that were about to succeed.
pub(crate) const ANNOUNCE_TIMEOUT: Duration = Duration::from_mins(2);

/// What a completed `-image` run did.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ImageReport {
    /// How many assets were provisioned **this run**.
    pub assets: u64,
    /// Payload bytes provisioned this run, **after decompression**.
    ///
    /// `u64`, and this is the counter that makes it matter: at 4 GB a `u32`
    /// total wraps into a plausible-looking smaller number, so a display would
    /// read `0.3 GB` after `4.3 GB` and look like a slow download rather than
    /// a bug.
    ///
    /// One of three numbers a run should report; see [`ImageOutcome`]. Counts
    /// fetched bytes only — an asset skipped because the container already
    /// held it contributes to [`Self::already_held`] and to nothing else,
    /// because reading its size would defeat the skip.
    pub bytes: u64,
    /// How many assets were already in the container and were not re-fetched.
    ///
    /// Zero on a first run and large on a resumed one, which is the number
    /// that tells a user whether an interrupted download picked up where it
    /// left off.
    pub already_held: u64,
    /// How many surveyed ids the service declined to serve.
    ///
    /// **The number that judges the survey rather than the download.** The id
    /// set is *every* distinct id in the dependency table (`eden_store::depend`),
    /// which may name more than the service serves. A run that fetched
    /// everything else and reports a large count here is telling you the
    /// set was too wide.
    ///
    /// It is deliberately **not** an error. Failing the run on the first
    /// refused id would abandon hours of good work over a question about
    /// which ids to ask for, and would destroy the count that answers it.
    pub not_served: u64,
    /// Whether every asset in the survey was accounted for.
    ///
    /// False only for an interruption. A *failure* does not produce a report
    /// at all. A run with [`Self::not_served`] above zero is still complete:
    /// every id was asked about and answered.
    pub complete: bool,
}

/// A run's three byte counters, which measure three different things.
///
/// **A ratio between the wrong pair means nothing**, so they are reported
/// separately rather than as one total:
///
/// - [`Self::wire_bytes`] is what came off the socket — **the publisher's**
///   compression of their own content.
/// - `report.bytes` is what those decompressed to — the actual payload.
/// - [`Self::container_bytes`] is Eden's archive on disk — **Eden's** codec
///   against the decompressed bytes, plus index, journal and superblock.
///
/// The archive's size is therefore a property of Eden's codec and has no
/// direct relation to how the publisher compressed the same content. If it lands
/// larger than the archive, that is a finding about the codec, not a failure.
///
/// # The trap in reading these three
///
/// **Two of them count this run and the third counts the whole archive.**
/// [`Self::wire_bytes`] and `report.bytes` cover only what *this* run
/// fetched; [`Self::container_bytes`] measures everything on disk, including
/// what earlier runs put there. On a **resumed** run — which, given
/// that resumption is mandatory, is the normal case — dividing the
/// third by the second divides a whole-archive numerator by a partial
/// denominator.
///
/// So: **a codec ratio requires one complete run from an empty container**,
/// and any other pairing is arithmetic on mismatched sets. The CLI labels the
/// figures and says so rather than trusting the reader to notice.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ImageOutcome {
    /// What the run provisioned.
    pub report: ImageReport,
    /// Bytes taken off the wire by completed transfers, before decompression.
    pub wire_bytes: u64,
    /// The container's size on disk, or `None` if it could not be measured.
    ///
    /// `None` rather than `0`: a zero would read as a finding.
    pub container_bytes: Option<u64>,
    /// The executable the service announced, which a Bootstrap survey asks
    /// for first; `None` for an explicit id list or an announcement without
    /// one. It is counted in [`Self::report`] like every other asset: once in
    /// `assets` or `already_held`, or in `not_served`.
    pub latest_exe: Option<AssetId>,
    /// Whether the container holds [`Self::latest_exe`] when the run ends.
    pub latest_exe_held: bool,
    /// What became of the missing and the damaged files.
    pub repair: RepairCounts,
}

/// What a run did about the files a container lacked or held damaged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RepairCounts {
    /// Damaged files replaced, each read back.
    pub repaired: u64,
    /// Damaged files left as they were.
    pub still_damaged: u64,
    /// Missing files now held.
    pub downloaded: u64,
    /// Missing files the service did not send.
    pub not_served: u64,
}

/// Why an `-image` run stopped.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ImageError {
    /// No id source was given and none could be derived.
    ///
    /// Reachable only from an [`Updates::Bootstrap`] whose seed is empty
    /// *and* whose dependency table names nothing — which would mean the
    /// service handed over a table that is not one.
    #[error("the survey found no updates to fetch")]
    SurveyEmpty,

    /// The provisioning chain could not be assembled.
    ///
    /// The container would not open, its writer was already taken, or there
    /// was no runtime to bind the transport to. Distinct from
    /// [`Self::Provisioning`] because nothing was downloaded and nothing was
    /// asked of the service — the run failed before it began.
    #[error("could not open the provisioning path")]
    Setup {
        /// The underlying failure, keeping `eden-store`'s classification.
        #[source]
        error: StoreError,
    },

    /// The file service never announced its ids, so the dependency table's id
    /// is unknown and there is nothing to enumerate from.
    #[error("the file service did not announce its ids")]
    NoAnnouncement {
        /// The underlying failure.
        #[source]
        error: StoreError,
    },

    /// The dependency table could not be fetched.
    #[error("could not fetch the dependency table {id}")]
    DependFetch {
        /// The id the service named.
        id: AssetId,
        /// The underlying failure.
        #[source]
        error: StoreError,
    },

    /// The dependency table arrived and did not parse.
    ///
    /// **Not a transport failure.** The bytes arrived intact and were checked
    /// against the service's own CRC; what failed is the format. Reporting it
    /// as a network problem would send someone to look at their connection.
    #[error("the dependency table {id} is not one")]
    DependParse {
        /// The id the service named.
        id: AssetId,
        /// The underlying failure.
        #[source]
        error: eden_store::DependError,
    },

    /// The announcement could not be recorded in the container.
    ///
    /// A reader converts the container's ids through the table the record
    /// names (`eden_store::provisioning_record`), so a run that fetched
    /// everything and recorded nothing would leave a container no pregame can
    /// open. Raised before the fetch rather than after it.
    #[error("could not record the announced dependency table {id}")]
    RecordAnnouncement {
        /// The table the service named.
        id: AssetId,
        /// The underlying failure.
        #[source]
        error: StoreError,
    },

    /// Provisioning failed for one asset, which fails the whole run.
    #[error("provisioning failed for asset {id}")]
    Provisioning {
        /// The asset that could not be provisioned.
        id: AssetId,
        /// The underlying failure, keeping `eden-store`'s classification.
        #[source]
        error: StoreError,
    },
}

/// Where the set of ids to fetch comes from.
///
/// **A parameter rather than a constant**, in both variants and for two
/// different reasons: an explicit list is what a test uses, and the seed is
/// compiled into the client and is not extracted yet, so it arrives from the
/// caller.
#[derive(Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum Updates {
    /// Exactly these ids, in this order.
    Explicit(Vec<AssetId>),
    /// The real thing: `seed`, then everything the service's dependency table
    /// names.
    ///
    /// `seed` is the ids compiled into the client.
    ///
    /// **An empty seed loses `-image` nothing.** The dependency table names
    /// every one of those ids, so enumerating the table already covers the
    /// seed. It is kept as a parameter
    /// because it still decides *order*: seeding puts the client's own starting
    /// files first, which is what an interrupted run wants to have finished.
    Bootstrap {
        /// The compiled-in seed ids, or empty.
        seed: Vec<AssetId>,
    },
}

/// A stop signal a run checks between assets.
///
/// Cloneable and thread-safe so the composition root can arm it from a signal
/// handler while the run blocks on the download.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    /// A signal nobody has raised.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks the run to stop after the asset in flight.
    ///
    /// **Between assets, not during one.** Aborting mid-transfer would gain a
    /// few seconds and lose the file; finishing it means the checkpoint that
    /// follows covers it.
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Whether a stop has been asked for.
    #[must_use]
    pub fn stopped(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Deduplicates an id list, keeping the caller's order.
///
/// A repeated id would be downloaded twice and would inflate the denominator
/// the progress display counts against.
fn distinct(ids: impl IntoIterator<Item = AssetId>) -> Vec<AssetId> {
    let mut seen = std::collections::HashSet::new();
    ids.into_iter().filter(|id| seen.insert(*id)).collect()
}

/// Assets requested at once.
///
/// **Sixteen because the client requests files in batches of at most 16** — it
/// is the client's behaviour rather than a tuning knob, so it is not Eden's
/// number to pick.
///
/// One request outstanding at a time is latency-bound, not bandwidth-bound:
/// nothing about that is visible in a test,
/// because a local double answers in microseconds — the round trip *is* the
/// cost, and only a real one has it.
///
/// **Not concurrency for its own sake, and deliberately not more.** The
/// service is the constraint; extra connections against it would buy nothing
/// and would be rude. This opens no extra connection at all — it is one
/// socket with more requests in flight on it, which is what the client does.
const REQUEST_WINDOW: usize = 16;

/// Fetches held at once, finished-but-unretired ones included.
///
/// [`REQUEST_WINDOW`] counts only fetches still **outstanding**; finished ones
/// wait here for the in-order retire, so a slow head does not stop the
/// refill. Four windows bounds the memory a stuck head
/// can pin — each entry holds one asset's bytes. Eden's number.
const MAX_UNRETIRED: usize = REQUEST_WINDOW.saturating_mul(4);

/// One fetch in flight.
struct Pending<'a> {
    id: AssetId,
    future: eden_store::BoxFuture<'a, Result<eden_store::Asset, StoreError>>,
    done: Option<Result<eden_store::Asset, StoreError>>,
}

/// Wakes the driving thread when any in-flight fetch makes progress.
struct Unpark(std::thread::Thread);

impl std::task::Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Provisions every asset in `work` through `source`, keeping
/// `REQUEST_WINDOW` fetches in flight.
///
/// An asset the chain already holds is **skipped** rather than fetched — see
/// the module docs, "Resumability" — and counted in
/// [`ImageReport::already_held`].
///
/// # Results are taken in submission order, and that is the whole design
///
/// `AssetSource::fetch_many` exists and is not used, because it delivers
/// completions in **arbitrary order** — right for a zone load, wrong here,
/// where a single failure has to stop the run and name the asset that caused
/// it. This keeps a queue instead: several fetches are outstanding, but they
/// are *retired* in the order they were submitted, so "the first asset that
/// failed" means the same thing it did when one was in flight at a time.
/// Futures still in flight behind a failure are dropped, which
/// `AssetSource`'s cancellation contract requires to leave no partial state.
///
/// The executor is fifteen lines of `std::task` for the same reason
/// `eden_store::block_on` is: `eden-client` has no runtime, and async here is
/// a completion-notification mechanism rather than an architecture.
///
/// # Errors
///
/// [`ImageError::Provisioning`] on the first asset that fails — **except an
/// id the service does not serve, or one discarded at the write**
/// (`StoreError::Discarded`), which is counted in
/// [`ImageReport::not_served`] and does not stop the run.
pub fn fetch_all(
    source: &dyn AssetSource,
    work: &[AssetId],
    progress: &mut Progress,
    cancel: &Cancel,
) -> Result<ImageReport, ImageError> {
    let mut report = ImageReport::default();
    let waker = std::task::Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut cx = std::task::Context::from_waker(&waker);

    let mut queued = work.iter();
    let mut inflight: std::collections::VecDeque<Pending<'_>> = std::collections::VecDeque::new();
    let mut stopping = false;

    loop {
        // Top the window up. A cancel stops new submissions but lets what is
        // already in flight finish, so the bytes on the wire are not wasted
        // and the checkpoint that follows covers them.
        while !stopping
            && inflight.len() < MAX_UNRETIRED
            && inflight.iter().filter(|p| p.done.is_none()).count() < REQUEST_WINDOW
        {
            if cancel.stopped() {
                stopping = true;
                break;
            }
            let Some(&id) = queued.next() else {
                break;
            };
            // No IO and no network: an in-memory index lookup, which is what
            // the trait's "must not block for more than microseconds"
            // contract buys. Skipping here is what makes a resumed run reach
            // its first new asset in milliseconds.
            if source.probe(id) == Presence::Present {
                report.already_held = report.already_held.saturating_add(1);
                progress.record(0, true);
                continue;
            }
            inflight.push_back(Pending {
                id,
                future: source.fetch(FetchRequest::one_off(id)),
                done: None,
            });
        }

        if inflight.is_empty() {
            break;
        }

        // Timed: what these polls cost this thread -- the hand-over to the
        // store's commit thread, and its backpressure when that queue is full
        // (`FetchTimings::inline_commit`).
        let polling = Instant::now();
        let mut finished = false;
        for pending in &mut inflight {
            if pending.done.is_none()
                && let std::task::Poll::Ready(result) = pending.future.as_mut().poll(&mut cx)
            {
                pending.done = Some(result);
                finished = true;
            }
        }
        progress.timings.inline_commit = progress
            .timings
            .inline_commit
            .saturating_add(polling.elapsed());
        progress.log_timings(false);

        // Retire in submission order, so the first failure is the first
        // failure and not merely the first one noticed.
        let mut retired = false;
        while inflight.front().is_some_and(|p| p.done.is_some()) {
            let Some(mut pending) = inflight.pop_front() else {
                break;
            };
            retired = true;
            let asset = match pending.done.take() {
                Some(Ok(asset)) => asset,
                // The one failure that is not one. See
                // `ImageReport::not_served`: an id nobody serves says the id set
                // was too wide. The service closes the connection on an unknown
                // id and `NetworkSource` turns that into `NotFound` and
                // rebuilds, so carrying on here is what makes the whole chain
                // fail safe. A file discarded at the write likewise (the
                // client drops a file that does not decompress, and the
                // download goes on).
                Some(Err(error @ (StoreError::NotFound { .. } | StoreError::Discarded { .. }))) => {
                    report.not_served = report.not_served.saturating_add(1);
                    tracing::info!(id = %pending.id, %error, "not served, or discarded at the write");
                    progress.record(0, true);
                    continue;
                }
                Some(Err(error)) => {
                    return Err(ImageError::Provisioning {
                        id: pending.id,
                        error,
                    });
                }
                // Unreachable: the loop condition tested `done.is_some` on
                // this very entry. `break` rather than a panic, because a
                // panic on a four-gigabyte download is a worse answer to an
                // impossible case than stopping is.
                None => break,
            };
            let bytes = u64::try_from(asset.bytes.len()).unwrap_or(u64::MAX);
            report.assets = report.assets.saturating_add(1);
            report.bytes = report.bytes.saturating_add(bytes);
            progress.record(bytes, false);
        }

        if !retired && !finished {
            // Head-of-line: every unretired slot is taken, its head is still
            // out, and something behind it is done -- the in-order retire is
            // holding the refill. Only a head slower than `MAX_UNRETIRED`
            // fetches reaches it.
            let blocked = inflight.len() >= MAX_UNRETIRED
                && inflight.iter().skip(1).any(|p| p.done.is_some());
            let parked = Instant::now();
            // Nothing finished: sleep until a waker fires. A spurious wake
            // costs one extra poll, which every well-behaved future tolerates.
            std::thread::park();
            if blocked {
                progress.timings.head_of_line = progress
                    .timings
                    .head_of_line
                    .saturating_add(parked.elapsed());
            }
        }
    }
    progress.log_timings(true);

    if stopping || cancel.stopped() {
        progress.finish(false);
        return Ok(report);
    }
    report.complete = true;
    progress.finish(true);
    Ok(report)
}

/// The whole mode: open the container, join it to the file service, survey,
/// and provision.
///
/// `root` of `None` resolves the platform default, creating
/// the container if it is not there — a first `-image` run starts from
/// nothing, which is the case the mode exists for.
///
/// **Two guarantees hold by construction, not by a test of this function**,
/// which has no transport seam (`eden-client` may not name `eden-network`):
/// every path after `bootstrap` reaches the checkpoint and the
/// clean close, and a Bootstrap survey records the announced
/// dependency table before the fetch starts (`eden_store::provisioning_record`).
/// Both are tested one layer down, on `eden_store::Provisioning`.
///
/// **Must be called from inside the composition root's tokio runtime.**
/// The runtime belongs to `eden-cli` so that *stop
/// accepting data → flush the checkpoint → drop the runtime* is expressible in
/// the one place that can see all three.
///
/// `eden-client` still names neither `eden-container` nor `eden-network`:
/// the chain is assembled by `eden_store::bootstrap`, the one
/// crate permitted to name both, behind a signature made of `std` types.
///
/// **`permit` is the only way past the dial gate**: `Some` lends the
/// session's [`LiveDial`] to the file transport alone
/// (`eden_store::bootstrap_live`); `None` keeps the loopback-only transport,
/// which refuses the file service's hosts before resolving them.
///
/// # Errors
///
/// [`ImageError::Setup`] if the chain cannot be assembled, then the survey's
/// own errors, then [`ImageError::Provisioning`] for the first asset that
/// fails.
pub fn image(
    root: Option<&Path>,
    updates: Updates,
    progress: &mut Progress,
    cancel: &Cancel,
    permit: Option<&LiveDial>,
) -> Result<ImageOutcome, ImageError> {
    progress.enter(Phase::Connecting);
    // Stored as the client stores it.
    let setup = |error| ImageError::Setup { error };
    let provisioning: Box<dyn FillChain> = match permit {
        Some(permit) => {
            Box::new(crate::setup::download::Announcing::open_live(root, permit).map_err(setup)?)
        }
        None => Box::new(eden_store::bootstrap(root).map_err(setup)?),
    };
    fill(provisioning, updates, progress, cancel)
}

/// What a fill runs over: `eden_store::Provisioning` (the container joined to
/// the file service), or a test's scripted service (the
/// launcher's download is tested over one; `eden-client` may not name
/// `eden-network`, so the seam is here and not a transport).
pub trait FillChain: Send {
    /// Waits for the service to announce its ids.
    ///
    /// # Errors
    ///
    /// As `Provisioning::server_ids`.
    fn server_ids(&self, timeout: Duration) -> Result<eden_store::ServerIds, StoreError>;
    /// The chain to fetch through: the container first.
    fn source(&self) -> &Arc<dyn AssetSource>;
    /// Records the announcement (and its origin) in the container.
    ///
    /// # Errors
    ///
    /// As `Provisioning::record_announcement`.
    fn record_announcement(&self, ids: eden_store::ServerIds) -> Result<(), StoreError>;
    /// Records whether the full download is finished (`Provisioning::record_download`); a
    /// chain that keeps no such record records nothing.
    ///
    /// # Errors
    ///
    /// As `Provisioning::record_download`.
    fn record_download(&self, state: eden_store::DownloadState) -> Result<(), StoreError> {
        let _ = state;
        Ok(())
    }
    /// The container's records of `ids` are damaged: they count as not held until replaced
    /// (`Provisioning::distrust`).
    fn distrust(&self, ids: &[AssetId]);
    /// Commits `bytes` over `id`'s record.
    ///
    /// # Errors
    ///
    /// As `Provisioning::replace`.
    fn replace(&self, id: AssetId, bytes: Arc<[u8]>) -> Result<(), StoreError>;
    /// Publishes an index snapshot.
    ///
    /// # Errors
    ///
    /// As `Provisioning::checkpoint`.
    fn checkpoint(&self) -> Result<(), StoreError>;
    /// Bytes off the wire.
    fn wire_bytes(&self) -> u64;
    /// The service's throughput split, when there is a service.
    fn throughput(&self) -> Option<eden_store::net::Throughput>;
    /// The container's size on disk.
    fn container_bytes(&self) -> Option<u64>;
    /// Ends the run cleanly.
    ///
    /// # Errors
    ///
    /// As `Provisioning::close`.
    fn close(self: Box<Self>) -> Result<(), StoreError>;
}

impl FillChain for eden_store::Provisioning {
    fn server_ids(&self, timeout: Duration) -> Result<eden_store::ServerIds, StoreError> {
        Self::server_ids(self, timeout)
    }

    fn source(&self) -> &Arc<dyn AssetSource> {
        Self::source(self)
    }

    fn record_announcement(&self, ids: eden_store::ServerIds) -> Result<(), StoreError> {
        Self::record_announcement(self, ids)
    }

    fn record_download(&self, state: eden_store::DownloadState) -> Result<(), StoreError> {
        Self::record_download(self, state)
    }

    fn distrust(&self, ids: &[AssetId]) {
        Self::distrust(self, ids);
    }

    fn replace(&self, id: AssetId, bytes: Arc<[u8]>) -> Result<(), StoreError> {
        Self::replace(self, id, bytes)
    }

    fn checkpoint(&self) -> Result<(), StoreError> {
        Self::checkpoint(self)
    }

    fn wire_bytes(&self) -> u64 {
        Self::wire_bytes(self)
    }

    fn throughput(&self) -> Option<eden_store::net::Throughput> {
        Some(Self::throughput(self))
    }

    fn container_bytes(&self) -> Option<u64> {
        Self::container_bytes(self)
    }

    fn close(self: Box<Self>) -> Result<(), StoreError> {
        Self::close(*self)
    }
}

/// [`image`] over an open chain: survey, provision, checkpoint and close.
///
/// # Errors
///
/// As [`image`], after the setup.
pub fn fill(
    provisioning: Box<dyn FillChain>,
    updates: Updates,
    progress: &mut Progress,
    cancel: &Cancel,
) -> Result<ImageOutcome, ImageError> {
    fill_within(
        provisioning,
        updates,
        progress,
        cancel,
        ANNOUNCE_TIMEOUT,
        &[],
    )
}

/// [`fill`], waiting at most `announce` for the service's announcement, and replacing the
/// `damaged` files the container holds (what its check found).
///
/// A damaged record stays until the new one is committed over it, and for good when the
/// service does not send the file. Damage alone does not record an unfinished download.
///
/// # Errors
///
/// As [`fill`].
pub fn fill_within(
    provisioning: Box<dyn FillChain>,
    updates: Updates,
    progress: &mut Progress,
    cancel: &Cancel,
    announce: Duration,
    damaged: &[AssetId],
) -> Result<ImageOutcome, ImageError> {
    // No `?` between the open and `close` below: a failed survey, a
    // cancelled run and a completed one all reach the checkpoint and the close.
    let mut latest_exe = None;
    // A full (Bootstrap) survey is a download of the whole container: it records
    // itself unfinished once the list names a file the container lacks, and finished
    // when every id is accounted for.
    let full = matches!(updates, Updates::Bootstrap { .. });
    let record = |state| {
        if full && let Err(error) = provisioning.record_download(state) {
            tracing::warn!(%error, ?state, "could not record the download's state");
        }
    };
    if !damaged.is_empty() {
        provisioning.distrust(damaged);
    }
    let mut repair = RepairCounts::default();
    let surveyed = survey(provisioning.as_ref(), updates, progress, cancel, announce);
    let outcome = surveyed.and_then(|surveyed| {
        latest_exe = surveyed.latest_exe;
        let source = provisioning.source().as_ref();
        let count = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
        let lacks = |id| source.probe(id) != Presence::Present;
        let broken: std::collections::HashSet<AssetId> = damaged.iter().copied().collect();
        // Index lookups: what is held is counted at once, not asked for.
        let listed = surveyed.work.len();
        let mut wanted = surveyed.work;
        // Damaged files the table does not list, but not Eden's own records: this run
        // writes those anew.
        let mut unlisted = damaged.to_vec();
        if !damaged.is_empty() {
            let named: std::collections::HashSet<AssetId> = wanted.iter().copied().collect();
            unlisted.retain(|id| !named.contains(id) && lacks(*id) && file_id(*id).is_some());
        }
        wanted.retain(|&id| lacks(id));
        let held = count(listed.saturating_sub(wanted.len()));
        let missing: Vec<AssetId> = wanted
            .iter()
            .copied()
            .filter(|id| !broken.contains(id))
            .collect();
        if !missing.is_empty() {
            record(eden_store::DownloadState::Incomplete);
        }
        // Every damaged file counts, also one the survey has replaced already.
        let to_do = wanted.len().saturating_add(unlisted.len());
        let all = missing.len().saturating_add(broken.len());
        progress.begin_with(
            held.saturating_add(count(all)),
            held,
            count(all.saturating_sub(to_do)),
        );
        if let (false, Some(ids)) = (unlisted.is_empty(), surveyed.ids) {
            replace_unlisted(provisioning.as_ref(), ids, &unlisted, progress, cancel)?;
        }
        let mut report = fetch_all(source, &wanted, progress, cancel)?;
        report.already_held = report.already_held.saturating_add(held);
        if report.complete {
            record(eden_store::DownloadState::Complete);
        }
        let read_back = |id: &AssetId| {
            !lacks(*id) && block_on(source.fetch(FetchRequest::one_off(*id))).is_ok()
        };
        repair.repaired = count(broken.iter().filter(|id| read_back(id)).count());
        repair.still_damaged = count(broken.len()).saturating_sub(repair.repaired);
        repair.not_served = count(missing.iter().filter(|&&id| lacks(id)).count());
        repair.downloaded = count(missing.len()).saturating_sub(repair.not_served);
        Ok(report)
    });
    // An index lookup, no IO: `probe` on the container arm.
    let latest_exe_held =
        latest_exe.is_some_and(|id| provisioning.source().probe(id) == Presence::Present);

    // The checkpoint runs on **every** path, which is the point: an
    // interrupted run wants it more than a completed one, because it is what
    // the next open replays instead of a long delta log. It is not the
    // durability -- every asset is already committed -- so a failure here is a
    // warning rather than the run's outcome.
    if let Err(error) = provisioning.checkpoint() {
        tracing::warn!(%error, "could not publish an index snapshot after -image");
    }
    let wire_bytes = provisioning.wire_bytes();
    progress.timings.network = provisioning.throughput();
    let container_bytes = provisioning.container_bytes();
    // A dropped writer leaves the container marked unclean, and every
    // later open then warns about a crash that did not happen. A failure is a
    // warning for the checkpoint's reason: nothing committed is at risk.
    if let Err(error) = provisioning.close() {
        tracing::warn!(%error, "could not record a clean close after -image");
    }

    Ok(ImageOutcome {
        report: outcome?,
        wire_bytes,
        container_bytes,
        latest_exe,
        latest_exe_held,
        repair,
    })
}

/// `id` as a game file's; `None` for one of Eden's own records.
fn file_id(id: AssetId) -> Option<u32> {
    u32::try_from(id.raw()).ok()
}

/// Replaces damaged files the dependency table does not list, before the listed ones, so
/// "unfinished" stands until both are done.
///
/// A container ported from an archive also holds the archive's other names for a file: a
/// baseId whose file has moved on, and the kind ids of the table and the executable. The
/// service answers such a baseId with its old revision, so these take their file's bytes.
/// Any other id is asked for itself.
fn replace_unlisted(
    chain: &dyn FillChain,
    announced: eden_store::ServerIds,
    ids: &[AssetId],
    progress: &mut Progress,
    cancel: &Cancel,
) -> Result<(), ImageError> {
    let source = chain.source();
    let fetch = |id: AssetId| block_on(source.fetch(FetchRequest::one_off(id)));
    let table = AssetId::from_raw(u64::from(announced.depend_table_id));
    let table_bytes = fetch(table)
        .map_err(|error| ImageError::DependFetch { id: table, error })?
        .bytes;
    let moved = eden_store::depend::conversions(&table_bytes)
        .map_err(|error| ImageError::DependParse { id: table, error })?;
    for &id in ids {
        if cancel.stopped() {
            break;
        }
        let file = file_id(id).and_then(|raw| {
            eden_store::kind_file(raw, announced).or_else(|| {
                let at = moved.binary_search_by_key(&raw, |&(base, _)| base).ok()?;
                moved.get(at).map(|&(_, file)| file)
            })
        });
        let replaced = match file {
            Some(file) => fetch(AssetId::from_raw(u64::from(file))).and_then(|asset| {
                chain.replace(id, Arc::clone(&asset.bytes))?;
                Ok(asset)
            }),
            None => fetch(id),
        };
        let bytes = match replaced {
            Ok(asset) => u64::try_from(asset.bytes.len()).unwrap_or(u64::MAX),
            Err(error @ (StoreError::NotFound { .. } | StoreError::Discarded { .. })) => {
                tracing::warn!(%id, %error, "a damaged file could not be replaced");
                0
            }
            Err(error) => return Err(ImageError::Provisioning { id, error }),
        };
        progress.record(bytes, false);
    }
    Ok(())
}

/// What a survey found to fetch.
struct Survey {
    /// Every id, in fetch order, each once.
    work: Vec<AssetId>,
    /// The announced executable, when a Bootstrap survey put it in `work`.
    latest_exe: Option<AssetId>,
    /// What the service announced to a Bootstrap survey.
    ids: Option<eden_store::ServerIds>,
}

/// A Bootstrap survey's fetch order: **the announced executable first**, then
/// the seed, then the table's ids, each once.
///
/// The exe first because it is the bootstrap machine's first question (*"do I
/// have the right executable"*), and because the table never
/// names it.
fn bootstrap_work(
    ids: eden_store::ServerIds,
    seed: Vec<AssetId>,
    named: Vec<AssetId>,
) -> Vec<AssetId> {
    distinct(ids.latest_exe().into_iter().chain(seed).chain(named))
}

/// How often the wait for the announcement looks at the stop signal.
const ANNOUNCE_SLICE: Duration = Duration::from_millis(250);

/// The announcement, waited for until `within` is over or `cancel` stops it.
fn announcement(
    provisioning: &dyn FillChain,
    cancel: &Cancel,
    within: Duration,
) -> Result<eden_store::ServerIds, StoreError> {
    let started = Instant::now();
    loop {
        let asked = Instant::now();
        let slice = ANNOUNCE_SLICE.min(within);
        match provisioning.server_ids(slice) {
            // An error before the slice is over is the service's own answer.
            Err(error)
                if cancel.stopped() || started.elapsed() >= within || asked.elapsed() < slice =>
            {
                return Err(error);
            }
            Err(_) => {}
            Ok(ids) => return Ok(ids),
        }
    }
}

/// Works out what to fetch.
///
/// This is the `Surveying` phase, and for
/// [`Updates::Bootstrap`] it is genuinely two steps — see the module docs.
///
/// # Errors
///
/// [`ImageError::NoAnnouncement`], [`ImageError::DependFetch`],
/// [`ImageError::DependParse`], or [`ImageError::SurveyEmpty`].
fn survey(
    provisioning: &dyn FillChain,
    updates: Updates,
    progress: &mut Progress,
    cancel: &Cancel,
    announce: Duration,
) -> Result<Survey, ImageError> {
    let mut latest_exe = None;
    let mut announced = None;
    let work = match updates {
        Updates::Explicit(ids) => distinct(ids),
        Updates::Bootstrap { seed } => {
            let ids = announcement(provisioning, cancel, announce)
                .map_err(|error| ImageError::NoAnnouncement { error })?;
            let table = AssetId::from_raw(u64::from(ids.depend_table_id));
            tracing::info!(
                depend_table = ids.depend_table_id,
                latest_exe = ids.latest_exe_id,
                "the file service announced its ids"
            );

            progress.enter(Phase::Index);
            let asset = block_on(provisioning.source().fetch(FetchRequest::one_off(table)))
                .map_err(|error| ImageError::DependFetch { id: table, error })?;
            // Files, not a baseId moved to another file (its answer is
            // the old revision; `depend::fetch_ids`).
            let named = eden_store::depend::fetch_ids(&asset.bytes)
                .map_err(|error| ImageError::DependParse { id: table, error })?;
            tracing::info!(ids = named.len(), "the dependency table named its ids");
            // On EVERY Bootstrap run, after the table is held and parses: a
            // service update announces a new table, and the container must
            // name the one it was built against (`provisioning_record`).
            provisioning
                .record_announcement(ids)
                .map_err(|error| ImageError::RecordAnnouncement { id: table, error })?;

            // The exe, then the seed: the ids the client itself starts from,
            // so an interrupted run has the most load-bearing files. The
            // table's own order follows, which is sorted by its second field
            // and therefore close to the order the service laid the files out
            // in. See `bootstrap_work`.
            latest_exe = ids.latest_exe();
            announced = Some(ids);
            bootstrap_work(ids, seed, named)
        }
    };
    if work.is_empty() {
        return Err(ImageError::SurveyEmpty);
    }
    Ok(Survey {
        work,
        latest_exe,
        ids: announced,
    })
}

/// Which part of an `-image` run is happening.
///
/// The phase, not the percentage, is what is always valid; bytes and speed
/// mean something only while downloading.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[non_exhaustive]
pub enum Phase {
    /// Opening the container and reaching the service.
    #[default]
    Connecting,
    /// Fetching and parsing the dependency table. **The total is unknown
    /// here**, and that is a fact about the protocol rather than a gap.
    Index,
    /// The denominator exists and the work is running.
    Downloading,
    /// Every asset accounted for.
    Complete,
}

impl Phase {
    const fn label(self) -> &'static str {
        match self {
            Self::Connecting => "connecting",
            Self::Index => "fetching the file index",
            Self::Downloading => "downloading",
            Self::Complete => "complete",
        }
    }
}

/// How often a run tells the terminal what it is doing.
///
/// **A time interval, not one line per asset.** At ~3 MB/s a per-file update
/// is noise and a per-minute update looks hung.
const TERMINAL_INTERVAL: Duration = Duration::from_secs(1);

/// The same, when stderr is redirected. A one-second cadence for an hour is
/// thousands of lines in a log nobody will read.
const PIPED_INTERVAL: Duration = Duration::from_secs(30);

/// Samples kept for the smoothed rate.
///
/// Eight, as the client: its speed is over a window of 8 samples of
/// `(bytes done, time)`, not the last interval.
/// **This is behaviour worth copying rather than a quirk to improve on** — an
/// unsmoothed rate on a long transfer jitters badly, and a jittering number is
/// one a watching user stops trusting.
const RATE_SAMPLES: usize = 8;

/// Counts a run and renders it, on an interval, to stderr.
///
/// # The three rules taken from the client, and why each one matters
///
/// 1. **The percentage freezes while the total is unknown.** The client keeps
///    its previous fraction when it cannot compute one. Eden shows *no*
///    percentage instead, which is the same honesty with less room to misread.
/// 2. **It never moves backwards.** The client's bar only rises; Eden takes the
///    running maximum. On an hour-long run a bar that jumps back is the thing
///    a user remembers.
/// 3. **Completion is by equality, not by the ratio reaching 100.** A run is
///    done when every asset is accounted for, and a rounding error must never
///    be able to say otherwise in either direction.
///
/// # What it never prints
///
/// Counts and ids only. Nothing here is a value a user supplied, so there is
/// nothing that could be echoed back at them.
#[derive(Debug)]
pub struct Progress {
    sink: Sink,
    interval: Duration,
    phase: Phase,
    started: Instant,
    last_render: Instant,
    /// `None` until the dependency table lands. The freeze rests on this.
    total: Option<u64>,
    done: u64,
    skipped: u64,
    /// Held at the survey's end ([`FillStatus::held`]).
    held: u64,
    bytes: u64,
    /// `(bytes so far, when)`, newest last, at most [`RATE_SAMPLES`].
    ring: std::collections::VecDeque<(u64, Instant)>,
    /// Tenths of a percent, ratcheted.
    percent: u64,
    line_open: bool,
    timings: FetchTimings,
    last_info: Instant,
    /// The launcher's typed progress (a
    /// channel of events, not stderr).
    observer: Option<Observer>,
    /// The permille last observed, so a run of 171,249 assets sends ~1,000.
    observed: Option<u64>,
}

/// What a [`Progress`] tells its observer: the phase, and the counts once the
/// dependency table gave the total (`None` before: no denominator).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FillStatus {
    /// The phase.
    pub phase: Phase,
    /// Assets accounted for (fetched, held or not served).
    pub done: u64,
    /// The survey's total, once known.
    pub total: Option<u64>,
    /// How many of them the container held when the survey ended; the rest were missing.
    pub held: u64,
}

/// The observer's callback.
struct Observer(Box<dyn FnMut(FillStatus) + Send>);

impl std::fmt::Debug for Observer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Observer")
    }
}

/// Where [`fetch_all`]'s own thread spent its time, for the throughput line.
/// Measurements only: nothing reads them to decide anything.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct FetchTimings {
    /// Parked with every unretired slot taken, the head not done and an
    /// entry behind the head done: capacity held by in-order retirement
    /// (head-of-line), during which no new request could be sent.
    pub head_of_line: Duration,
    /// Inside the fetch futures' polls on this thread: the write-through's
    /// hand-over to the store's commit thread, including the wait when that
    /// queue is full.
    pub inline_commit: Duration,
    /// The file service's split at the end of the run, when the chain had
    /// one.
    pub network: Option<eden_store::net::Throughput>,
}

/// How often [`fetch_all`] logs its timings (`info`, target
/// `eden_client::image`), matching the file-service driver's line.
const TIMINGS_INTERVAL: Duration = Duration::from_secs(30);

/// Where a [`Progress`] writes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sink {
    /// A terminal: one line, rewritten in place.
    Terminal,
    /// A pipe or a file: one line per interval, appended.
    Piped,
    /// Nothing at all.
    Silent,
}

impl Progress {
    /// A reporter writing to stderr, choosing its cadence from whether stderr
    /// is a terminal.
    #[must_use]
    pub fn to_stderr() -> Self {
        if std::io::stderr().is_terminal() {
            Self::with_sink(Sink::Terminal, TERMINAL_INTERVAL)
        } else {
            Self::with_sink(Sink::Piped, PIPED_INTERVAL)
        }
    }

    /// A reporter that renders nothing, for a caller with its own display and
    /// for every test in this module.
    #[must_use]
    pub fn silent() -> Self {
        Self::with_sink(Sink::Silent, TERMINAL_INTERVAL)
    }

    fn with_sink(sink: Sink, interval: Duration) -> Self {
        let now = Instant::now();
        Self {
            sink,
            interval,
            phase: Phase::Connecting,
            started: now,
            last_render: now,
            total: None,
            done: 0,
            skipped: 0,
            held: 0,
            bytes: 0,
            ring: std::collections::VecDeque::with_capacity(RATE_SAMPLES),
            percent: 0,
            line_open: false,
            timings: FetchTimings::default(),
            last_info: now,
            observer: None,
            observed: None,
        }
    }

    /// A silent reporter that tells `observe` each phase, the total, and the
    /// count at each permille and at the end.
    #[must_use]
    pub fn observed(observe: impl FnMut(FillStatus) + Send + 'static) -> Self {
        let mut progress = Self::silent();
        progress.observer = Some(Observer(Box::new(observe)));
        progress
    }

    /// Tells the observer, at most once per permille unless `force`.
    fn notify(&mut self, force: bool) {
        let Some(observer) = self.observer.as_mut() else {
            return;
        };
        let permille = self.total.map(|t| {
            self.done
                .saturating_mul(1000)
                .checked_div(t)
                .unwrap_or(1000)
        });
        if !force && self.observed == permille {
            return;
        }
        self.observed = permille;
        (observer.0)(FillStatus {
            phase: self.phase,
            done: self.done,
            total: self.total,
            held: self.held,
        });
    }

    /// Where the fetch loop's time went so far. See [`FetchTimings`].
    #[must_use]
    pub const fn timings(&self) -> FetchTimings {
        self.timings
    }

    /// Logs the timings at `info` when [`TIMINGS_INTERVAL`] has passed, or
    /// always when `last`.
    fn log_timings(&mut self, last: bool) {
        if !last && self.last_info.elapsed() < TIMINGS_INTERVAL {
            return;
        }
        self.last_info = Instant::now();
        tracing::info!(
            assets = self.done,
            head_of_line_s = self.timings.head_of_line.as_secs_f64(),
            inline_commit_s = self.timings.inline_commit.as_secs_f64(),
            "image: fetch loop timings"
        );
    }

    /// Which part of the run is happening.
    #[must_use]
    pub const fn phase(&self) -> Phase {
        self.phase
    }

    /// Moves to a phase and says so.
    pub fn enter(&mut self, phase: Phase) {
        self.phase = phase;
        self.write(&format!("\n-image: {}\n", phase.label()));
        self.notify(true);
    }

    /// Publishes the total, which ends the freeze.
    ///
    /// The definite moment the module docs describe: before this there is no
    /// denominator and no percentage; after it there are both.
    pub fn begin(&mut self, total: u64) {
        self.begin_with(total, 0, 0);
    }

    /// [`Self::begin`] with `held` of the total already in the container, and `done` more
    /// seen to during the survey.
    fn begin_with(&mut self, total: u64, held: u64, done: u64) {
        self.phase = Phase::Downloading;
        self.held = held;
        self.done = self.done.saturating_add(held).saturating_add(done);
        self.skipped = self.skipped.saturating_add(held);
        self.total = Some(total);
        self.started = Instant::now();
        self.last_render = self.started;
        self.ring.clear();
        self.ring.push_back((0, self.started));
        self.write(&format!("-image: {total} assets to provision\n"));
        self.notify(true);
    }

    /// Records one asset, and renders if the interval has elapsed.
    fn record(&mut self, bytes: u64, already_held: bool) {
        self.done = self.done.saturating_add(1);
        self.bytes = self.bytes.saturating_add(bytes);
        if already_held {
            self.skipped = self.skipped.saturating_add(1);
        }
        self.notify(false);
        if self.last_render.elapsed() >= self.interval {
            self.sample();
            self.render(false);
        }
    }

    /// Renders the closing line, whatever the interval says.
    fn finish(&mut self, complete: bool) {
        if complete {
            self.phase = Phase::Complete;
        }
        self.notify(true);
        self.sample();
        self.render(true);
    }

    /// Adds one point to the rate window, dropping the oldest.
    fn sample(&mut self) {
        if self.ring.len() >= RATE_SAMPLES {
            self.ring.pop_front();
        }
        self.ring.push_back((self.bytes, Instant::now()));
    }

    /// Bytes per second across the whole window, rounded as the client rounds.
    ///
    /// `(Δbytes * 1000 + Δt/2) / Δt` — the `+ Δt/2` is round-to-nearest, kept
    /// so the two produce the same number.
    fn smoothed_rate(&self) -> u64 {
        let (Some((old_bytes, old_at)), Some((new_bytes, new_at))) =
            (self.ring.front(), self.ring.back())
        else {
            return 0;
        };
        let ms = u64::try_from(new_at.saturating_duration_since(*old_at).as_millis())
            .unwrap_or(u64::MAX);
        let delta = new_bytes.saturating_sub(*old_bytes);
        delta
            .saturating_mul(1000)
            .saturating_add(ms.checked_div(2).unwrap_or(0))
            .checked_div(ms)
            .unwrap_or(0)
    }

    /// The ratcheted percentage in tenths, or `None` while it is frozen.
    ///
    /// Completion is decided by **equality** — `done == total` — and never by
    /// the ratio, so a run cannot report 100% with work left or 99.9% with
    /// none.
    fn ratchet(&mut self) -> Option<u64> {
        let total = self.total?;
        if self.done >= total {
            self.percent = 1000;
            return Some(1000);
        }
        let candidate = self
            .done
            .saturating_mul(1000)
            .checked_div(total)
            .unwrap_or(0);
        self.percent = self.percent.max(candidate);
        Some(self.percent)
    }

    /// The line, as a value.
    ///
    /// Separate from writing it so a test can assert on the text, and so the
    /// clock is an argument — a rendering that consults `Instant::now` is
    /// one no test can pin down.
    fn line(&mut self, elapsed: Duration, last: bool) -> String {
        let rate = self.smoothed_rate();
        let percent = self.ratchet();
        let mut line = String::from("-image: ");

        match percent {
            Some(tenths) => {
                let whole = tenths.checked_div(10).unwrap_or(0);
                let tenth = tenths.checked_rem(10).unwrap_or(0);
                let _: Result<(), std::fmt::Error> = write!(line, "{whole}.{tenth}% · ");
            }
            // The freeze, rendered: a placeholder number would be a lie.
            None => line.push_str("--% · "),
        }

        match self.total {
            Some(total) => {
                let _: Result<(), std::fmt::Error> = write!(line, "{}/{total} assets", self.done);
            }
            // An unknown total is never rendered as a count.
            None => {
                let _: Result<(), std::fmt::Error> = write!(line, "{}/? assets", self.done);
            }
        }

        let _: Result<(), std::fmt::Error> = write!(
            line,
            " · {} · {}/s · {} elapsed",
            human_bytes(self.bytes),
            human_bytes(rate),
            human_secs(elapsed.as_secs()),
        );
        if self.skipped > 0 {
            let _: Result<(), std::fmt::Error> = write!(line, " · {} already held", self.skipped);
        }
        // No estimate while the denominator is still an unknown, and none once
        // there is nothing left to estimate. Arithmetic on an unknown total
        // would be a number with no meaning presented as a time.
        // The estimate is based on assets **actually fetched**, not on assets
        // retired. On a resumed run the first thousands are skipped in
        // milliseconds, and dividing by those gives an ETA of minutes that
        // then climbs for hours. Counting only fetches assumes
        // every remaining asset still needs one, which is the worst case, so
        // the number starts pessimistic and improves. An estimate that only
        // gets better is the one a person watching for an hour can use.
        if !last
            && let Some(total) = self.total
            && let fetched = self.done.saturating_sub(self.skipped)
            && fetched > 0
            && let remaining = total.saturating_sub(self.done)
            && remaining > 0
        {
            let eta = elapsed
                .as_secs()
                .saturating_mul(remaining)
                .checked_div(fetched)
                .unwrap_or(0);
            let _: Result<(), std::fmt::Error> = write!(line, " · ~{} left", human_secs(eta));
        }
        line
    }

    fn render(&mut self, last: bool) {
        if self.sink == Sink::Silent {
            return;
        }
        let elapsed = self.started.elapsed();
        let line = self.line(elapsed, last);
        self.last_render = Instant::now();
        match self.sink {
            // `\r` and no newline: the line is rewritten in place. Padded to
            // clear a longer previous line, so a shrinking number does not
            // leave its old digits behind.
            Sink::Terminal if !last => {
                self.write(&format!("\r{line:<110}"));
                self.line_open = true;
            }
            Sink::Terminal | Sink::Piped => {
                let prefix = if self.line_open { "\r" } else { "" };
                self.write(&format!("{prefix}{line:<110}\n"));
                self.line_open = false;
            }
            Sink::Silent => {}
        }
    }

    fn write(&mut self, text: &str) {
        if self.sink == Sink::Silent {
            return;
        }
        let mut err = std::io::stderr().lock();
        // A terminal that will not take the line is not a reason to fail an
        // hour-long download, and there is nowhere left to report it to.
        drop(err.write_all(text.as_bytes()));
        drop(err.flush());
    }
}

impl Default for Progress {
    fn default() -> Self {
        Self::silent()
    }
}

/// `1.4 GiB`, `812.0 MiB`, `47 B`.
fn human_bytes(bytes: u64) -> String {
    const UNITS: [(u64, &str); 3] = [
        (1024 * 1024 * 1024, "GiB"),
        (1024 * 1024, "MiB"),
        (1024, "KiB"),
    ];
    for (scale, name) in UNITS {
        if bytes >= scale {
            let whole = bytes.checked_div(scale).unwrap_or(0);
            let tenths = bytes
                .checked_rem(scale)
                .unwrap_or(0)
                .saturating_mul(10)
                .checked_div(scale)
                .unwrap_or(0);
            return format!("{whole}.{tenths} {name}");
        }
    }
    format!("{bytes} B")
}

/// `4:12:07`, `52:10`, `0:09`.
fn human_secs(secs: u64) -> String {
    let hours = secs.checked_div(3600).unwrap_or(0);
    let minutes = secs
        .checked_rem(3600)
        .unwrap_or(0)
        .checked_div(60)
        .unwrap_or(0);
    let seconds = secs.checked_rem(60).unwrap_or(0);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests;
