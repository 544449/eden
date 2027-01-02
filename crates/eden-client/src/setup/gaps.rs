//! The files a player's own `Gw.dat` lacks, from the file service.
//!
//! The game downloads a file when it first needs it, so an archive holds what
//! its owner has met: a costume never worn there is not in it. A live session
//! over an archive asks the file service for such a file ([`ArchiveGaps`]).
//!
//! - **Nothing is dialled until a file is missing.** The first one opens the
//!   session's [`OnDemandSession`], on a thread of its own.
//! - **The archive is never written.** What is fetched is kept in a container
//!   of its own ([`gaps_root`]), beside the one a whole download fills, so it
//!   is not taken for a download.
//! - **Without the service play goes on as before**: a file that cannot be had
//!   is not found. A reader waits at most [`OPEN_WAIT`] for the connection, and
//!   after a failure it is tried again no sooner than [`OPEN_RETRY`].
//! - A file the service refuses is not asked for again in the session.

use std::collections::HashSet;
use std::future::poll_fn;
use std::path::{Path, PathBuf};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};
use std::time::{Duration, Instant};

use eden_core::AssetId;
use eden_store::{Asset, AssetSource, BoxFuture, Completion, FetchRequest, Presence, StoreError};

use super::download::OnDemandSession;
use super::machine::Problem;

/// How long a reader waits for the connection before it goes on without.
const OPEN_WAIT: Duration = Duration::from_secs(10);
/// The least time from a failed connection to the next try.
const OPEN_RETRY: Duration = Duration::from_mins(1);
/// The folder's name, beside the whole download's.
const GAPS_DIR: &str = "eden.missing-files";
const ORIGIN: &str = "archive-gaps";

/// Joins the container at the given folder to the file service.
pub type OpenGaps = Box<dyn Fn(&Path) -> Result<OnDemandSession, Problem> + Send + Sync>;

/// Where the fetched files are kept: beside the whole download's `container`.
#[must_use]
pub fn gaps_root(container: &Path) -> PathBuf {
    container.with_file_name(GAPS_DIR)
}

/// The connection's state.
#[derive(Debug)]
enum State {
    /// Not open; no try before the moment, if any.
    Shut(Option<Instant>),
    /// Being opened; `true` once readers no longer wait for it.
    Opening(bool),
    /// The session and the chain its readers get.
    Open(OnDemandSession, Arc<dyn AssetSource>),
    /// The game session ended.
    Ended,
}

/// What the readers and the opening thread share.
struct Shared {
    root: PathBuf,
    open: OpenGaps,
    state: Mutex<State>,
    /// The readers waiting for the connection.
    waiting: Mutex<Vec<Waker>>,
    /// The files the service refused.
    refused: Mutex<HashSet<AssetId>>,
}

fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArchiveGaps")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl Shared {
    fn wake(&self) {
        let waiting = std::mem::take(&mut *lock(&self.waiting));
        waiting.into_iter().for_each(Waker::wake);
    }

    /// Opens the connection on a thread, with another that ends the wait for
    /// it. The state is [`State::Opening`] already.
    fn start(self: &Arc<Self>) -> std::io::Result<()> {
        let late = Arc::clone(self);
        std::thread::Builder::new()
            .name("archive-gaps-wait".into())
            .spawn(move || {
                std::thread::sleep(OPEN_WAIT);
                if let State::Opening(gone_on) = &mut *lock(&late.state) {
                    *gone_on = true;
                }
                late.wake();
            })?;
        let shared = Arc::clone(self);
        std::thread::Builder::new()
            .name("archive-gaps-open".into())
            .spawn(move || shared.finish((shared.open)(&shared.root)))?;
        Ok(())
    }

    /// The opening ended with `opened`.
    fn finish(&self, opened: Result<OnDemandSession, Problem>) {
        let next = opened
            .map_err(|problem| problem.message)
            .and_then(|session| {
                // The one chain every reader of a served container gets.
                eden_store::bootstrap_container_then_legacy(Some(&self.root), None)
                    .map(|chain| State::Open(session, Arc::clone(chain.source())))
                    .map_err(|error| error.to_string())
            })
            .unwrap_or_else(|reason| {
                tracing::warn!(reason, "files missing from Gw.dat cannot be downloaded now");
                State::Shut(Instant::now().checked_add(OPEN_RETRY))
            });
        let unused = {
            let mut state = lock(&self.state);
            if matches!(*state, State::Ended) {
                next
            } else {
                std::mem::replace(&mut *state, next)
            }
        };
        // A session opened too late closes here, outside the lock.
        drop(unused);
        self.wake();
    }

    /// The service's chain, opened when it is not; `None` when it cannot be
    /// had now.
    async fn chain(self: &Arc<Self>) -> Option<Arc<dyn AssetSource>> {
        poll_fn(|cx| {
            let mut state = lock(&self.state);
            match &*state {
                State::Open(_, chain) => return Poll::Ready(Some(Arc::clone(chain))),
                State::Ended | State::Opening(true) => return Poll::Ready(None),
                State::Shut(Some(next)) if Instant::now() < *next => return Poll::Ready(None),
                State::Opening(false) => {}
                State::Shut(_) => {
                    *state = State::Opening(false);
                    if let Err(error) = self.start() {
                        tracing::warn!(%error, "no thread to download missing files");
                        *state = State::Shut(Instant::now().checked_add(OPEN_RETRY));
                        return Poll::Ready(None);
                    }
                }
            }
            // Under the state's lock: the opening cannot end in between.
            lock(&self.waiting).push(cx.waker().clone());
            Poll::Pending
        })
        .await
    }
}

/// The source behind the archive.
#[derive(Debug)]
struct Gaps(Arc<Shared>);

impl Gaps {
    /// The chain for `id`, or why there is none.
    async fn chain(&self, id: AssetId) -> Result<Arc<dyn AssetSource>, StoreError> {
        let missing = StoreError::NotFound { id, origin: ORIGIN };
        if id.raw() == 0 || lock(&self.0.refused).contains(&id) {
            return Err(missing);
        }
        self.0.chain().await.ok_or(missing)
    }

    /// `got`, a refusal noted.
    fn note(&self, id: AssetId, got: &Result<Asset, StoreError>) {
        if matches!(got, Err(StoreError::NotFound { .. })) {
            lock(&self.0.refused).insert(id);
        }
    }
}

impl AssetSource for Gaps {
    fn name(&self) -> &'static str {
        ORIGIN
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        Box::pin(async move {
            let got = self.chain(req.id).await?.fetch(req).await;
            self.note(req.id, &got);
            if got.is_ok() {
                tracing::info!(file = req.id.raw(), "a file missing from Gw.dat was had");
            }
            got
        })
    }

    /// The service keeps no numbered streams; a caller asks for the file next.
    fn fetch_stream(&self, id: AssetId, stream: u16) -> BoxFuture<'_, Result<Asset, StoreError>> {
        Box::pin(async move { self.chain(id).await?.fetch_stream(id, stream).await })
    }

    fn probe(&self, id: AssetId) -> Presence {
        if id.raw() == 0 || lock(&self.0.refused).contains(&id) {
            return Presence::Absent;
        }
        match &*lock(&self.0.state) {
            State::Open(_, chain) => chain.probe(id),
            State::Ended => Presence::Absent,
            State::Shut(_) | State::Opening(_) => Presence::Unknown,
        }
    }

    fn fetch_many(&self, ids: Vec<AssetId>, out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            for id in ids {
                let req = FetchRequest::one_off(id);
                let result = self.fetch(req).await;
                let request = req.request;
                if out
                    .send(Completion {
                        id,
                        request,
                        result,
                    })
                    .is_err()
                {
                    return;
                }
            }
        })
    }
}

/// A live session's missing files (module docs). While it lives, every chain
/// opened over its archive has the file service behind it. Dropping it closes
/// the connection and the container of the fetched files.
#[derive(Debug)]
pub struct ArchiveGaps {
    serving: Option<eden_store::OnDemand>,
    shared: Arc<Shared>,
}

impl ArchiveGaps {
    /// Serves `archive`'s missing files through `open`, kept under `root`.
    /// Before the session's first reader.
    #[must_use]
    pub fn serve(archive: &Path, root: PathBuf, open: OpenGaps) -> Self {
        let shared = Arc::new(Shared {
            root,
            open,
            state: Mutex::new(State::Shut(None)),
            waiting: Mutex::default(),
            refused: Mutex::default(),
        });
        let source = Arc::new(Gaps(Arc::clone(&shared)));
        Self {
            serving: Some(eden_store::serve_behind_archive(archive, source)),
            shared,
        }
    }

    /// The source behind the archive.
    #[cfg(test)]
    pub(crate) fn source(&self) -> impl AssetSource + use<> {
        Gaps(Arc::clone(&self.shared))
    }
}

impl Drop for ArchiveGaps {
    fn drop(&mut self) {
        drop(self.serving.take());
        let last = std::mem::replace(&mut *lock(&self.shared.state), State::Ended);
        self.shared.wake();
        if let State::Open(session, chain) = last {
            drop(chain);
            drop(session);
        }
    }
}
