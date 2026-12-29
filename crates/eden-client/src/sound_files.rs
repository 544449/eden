//! The `.dat` files the sound engine reads: sound scripts, MP3 assets and
//! `CategorySettings.ini`, by file id (audio uses the
//! archive's ordinary addressing).
//!
//! A thin reader so the composition root can hand `eden-audio` a byte source
//! without naming `eden-store` itself (`eden-audio` has no storage edge).
//!
//! **No read waits for the network on the caller's thread**
//! ([`SoundFiles::poll`]). A file this machine holds (Eden's container or
//! `Gw.dat`) is read at once, and is missing if it will not read. Any other is
//! fetched on a thread of its own and handed over when the caller asks again.
//! A failed fetch is tried again after [`retry_delay`]: a dropped connection
//! for as long as the file is asked for, a file that came and was refused
//! until the third refusal. "There is no such file" is final, and so is a
//! refusal the same bytes would meet again: the network is not asked any
//! more, but the file is read once it is on this machine after all.
//!
//! Eden-original.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::Poll;
use std::time::{Duration, Instant};

use eden_core::AssetId;
use eden_store::{AssetSource, LegacyArchiveSource, Presence, StoreError};

use crate::setup::download::retry_delay;

/// The most fetches at once; a file past it waits for a later poll.
const MAX_FETCHES: usize = 8;

/// How long a fetched file nobody asked for again is kept.
const KEEP_LANDED: Duration = Duration::from_secs(30);

/// The most times a file is fetched whole and refused.
const MAX_REFUSALS: u32 = 3;

/// The fetches of a file that failed so far.
#[derive(Clone, Copy, Debug, Default)]
struct Failures {
    all: u32,
    /// Those that were no dropped connection.
    refused: u32,
}

/// Where a file that is not on this machine stands.
#[derive(Debug)]
enum Fetch {
    /// On its thread.
    Running,
    /// Here, since then.
    Landed(Arc<[u8]>, Instant),
    /// There is no such file, or none that can be used. Kept: the network is
    /// not asked again.
    Absent,
    /// Not tried again before `again`.
    Failed { failures: Failures, again: Instant },
}

/// The fetches by file id.
#[derive(Debug, Default)]
struct Fetches {
    files: HashMap<u32, Fetch>,
    running: usize,
}

fn lock(fetches: &Mutex<Fetches>) -> MutexGuard<'_, Fetches> {
    fetches.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The game's files, read by file id.
#[derive(Debug)]
pub struct SoundFiles {
    source: Arc<dyn AssetSource>,
    fetches: Arc<Mutex<Fetches>>,
}

impl SoundFiles {
    /// Opens `game_dat`.
    ///
    /// # Errors
    ///
    /// The archive's open error, as text.
    pub fn open(game_dat: &Path) -> Result<Self, String> {
        LegacyArchiveSource::open(game_dat)
            .map(|source| Self::open_source(Arc::new(source)))
            .map_err(|e| e.to_string())
    }

    /// Over any game-data source.
    #[must_use]
    pub fn open_source(source: Arc<dyn AssetSource>) -> Self {
        Self {
            source,
            fetches: Arc::default(),
        }
    }

    /// File `file_id`'s decompressed bytes, or `None` if it is absent or will
    /// not read. **Waits for the network** when the file is not on this
    /// machine; a frame uses [`Self::poll`].
    #[must_use]
    pub fn read(&self, file_id: u32) -> Option<Arc<[u8]>> {
        crate::geometry::fetch(&*self.source, file_id).ok()
    }

    /// File `file_id`'s decompressed bytes; `Ready(None)` when there is no
    /// such file or none that can be used; `Pending` while it is fetched or
    /// waits to be tried again. See the module docs.
    pub fn poll(&self, file_id: u32) -> Poll<Option<Arc<[u8]>>> {
        self.poll_at(file_id, Instant::now())
    }

    /// [`Self::poll`] at `now`.
    fn poll_at(&self, file_id: u32, now: Instant) -> Poll<Option<Arc<[u8]>>> {
        let mut fetches = lock(&self.fetches);
        // `None`: given up on.
        let failures = match fetches.files.get(&file_id) {
            None => Some(Failures::default()),
            Some(Fetch::Running) => return Poll::Pending,
            Some(Fetch::Absent) => None,
            Some(Fetch::Failed { again, .. }) if now < *again => return Poll::Pending,
            Some(Fetch::Failed { failures, .. }) => Some(*failures),
            Some(Fetch::Landed(bytes, _)) => {
                let bytes = Arc::clone(bytes);
                fetches.files.remove(&file_id);
                return Poll::Ready(Some(bytes));
            }
        };
        // `Unknown`: only the network can say. Anything else answers from this
        // machine, at once: also for a file given up on, which the background
        // download may have stored since.
        let id = AssetId::from_raw(u64::from(file_id));
        if self.source.probe(id) != Presence::Unknown {
            fetches.files.remove(&file_id);
            drop(fetches);
            return Poll::Ready(self.read(file_id));
        }
        let Some(failures) = failures else {
            return Poll::Ready(None);
        };
        self.start(&mut fetches, file_id, failures, now);
        Poll::Pending
    }

    /// Fetches `file_id` on a thread of its own, unless [`MAX_FETCHES`] run.
    fn start(&self, fetches: &mut Fetches, file_id: u32, failures: Failures, now: Instant) {
        if fetches.running >= MAX_FETCHES {
            return;
        }
        fetches.files.retain(|_, f| {
            !matches!(f, Fetch::Landed(_, at) if now.saturating_duration_since(*at) > KEEP_LANDED)
        });
        let source = Arc::clone(&self.source);
        let shared = Arc::clone(&self.fetches);
        // Not joined: a fetch may wait a minute on a dead connection.
        let thread = std::thread::Builder::new()
            .name("eden-sound-fetch".to_owned())
            .spawn(move || {
                let left = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    settle(crate::geometry::fetch(&*source, file_id), file_id, failures)
                }))
                .unwrap_or_else(|_| refused(failures));
                let mut fetches = lock(&shared);
                fetches.running = fetches.running.saturating_sub(1);
                fetches.files.insert(file_id, left);
            });
        let state = match thread {
            Ok(_) => {
                fetches.running = fetches.running.saturating_add(1);
                Fetch::Running
            }
            Err(error) => {
                tracing::warn!(file_id, %error, "sound files: no thread for a fetch");
                failed(failures)
            }
        };
        fetches.files.insert(file_id, state);
    }
}

/// What a finished fetch of `file_id` leaves, after `failures` failed ones.
fn settle(read: Result<Arc<[u8]>, StoreError>, file_id: u32, failures: Failures) -> Fetch {
    let error = match read {
        Ok(bytes) => return Fetch::Landed(bytes, Instant::now()),
        Err(StoreError::NotFound { .. }) => return Fetch::Absent,
        Err(error) => error,
    };
    tracing::debug!(file_id, ?failures, %error, "sound files: a fetch failed");
    match error {
        StoreError::Network { .. } => failed(failures),
        // The service has only these bytes for the file. `Integrity` comes
        // after the source's own tries at other servers.
        StoreError::Integrity { .. } | StoreError::WrongAsset { .. } => Fetch::Absent,
        // `Protocol` may be another file's fault, on the same connection;
        // `Discarded` one that this file needs and that did not come; a file
        // that came and could not be stored may find room later.
        _ => refused(failures),
    }
}

/// One more failure after `failures`, and the pause it brings.
fn failed(mut failures: Failures) -> Fetch {
    failures.all = failures.all.saturating_add(1);
    let now = Instant::now();
    Fetch::Failed {
        failures,
        again: now.checked_add(retry_delay(failures.all)).unwrap_or(now),
    }
}

/// [`failed`], final at the [`MAX_REFUSALS`]th.
fn refused(mut failures: Failures) -> Fetch {
    failures.refused = failures.refused.saturating_add(1);
    if failures.refused >= MAX_REFUSALS {
        return Fetch::Absent;
    }
    failed(failures)
}

#[cfg(test)]
mod tests;
