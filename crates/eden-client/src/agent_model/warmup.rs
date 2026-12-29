//! Expanding the player skeleton files before the first player of each
//! profession arrives.
//!
//! The client expands a skeleton file when a model first needs it: the
//! decompression merges the files its `0x0BBD` names, then the skeleton load
//! loads the `0x0FA8` ones (`super::load_cache`). Eden did the same on the
//! frame thread, 65-150 ms for the first player of each profession. This does
//! that work early — from the pregame on, while the screens wait on the servers
//! — on a worker thread, and hands each finished skeleton to every
//! [`super::AgentLoader`] that subscribed, which takes it into its `LoadCache`
//! between loads (`LoadCache::drain_warm`). A loader that needs a skeleton
//! still in flight expands it itself, as before; nothing ever waits on the
//! worker.
//!
//! **No shared cache.** The worker keeps what it finished (`Arc`s) and sends
//! each subscriber its own copy of the handles over a channel; each loader's
//! cache stays its own, on its own thread.
//!
//! **What it warms**: the skeleton file of every `(race, profession, sex)` a
//! bare body resolves to (`resolve_dyed`), 20 files on the retail archive;
//! the account's own characters first once the roster is known
//! ([`AgentWarmup::prioritize`]). On Android only those characters' skeletons
//! (`first_queue`). Each is the skeleton's runtime form, its
//! `0x0FA1`/`0x0FA6`/`0x0FA8` chunks and every additional file the merge
//! expanded: pure CPU over the read-only asset chain, no GPU, no sends. The
//! NPCs an outpost will need are not warmed: their model ids arrive with
//! the instance (`86`), after the pregame.
//!
//! Memory: all 20 measured 27 MB of skeleton forms and 100 MB of additional
//! files, held by the worker for the session and shared (not copied) with the loaders.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};

use eden_assets::composite::{
    Appearance, CHAR_APPEARANCE_RACES, CHAR_APPEARANCE_SEXES, CHAR_PROFESSIONS,
    COMPOSITE_DATA_FILE_ID, CompositeData, Profession, Race, Sex, resolve_dyed,
};
use eden_store::AssetSource;

use super::load_cache::SkeletonChunks;
use super::model::skeleton_of;
use crate::geometry::{RuntimeForm, fetch, fetch_runtime_form_keeping};

/// The worker thread's name.
const THREAD_NAME: &str = "agent-warmup";

/// The first profession index a player can have (`0` is the client's
/// `None`).
const FIRST_PROFESSION: u8 = 1;

/// One finished skeleton file, as a loader's `LoadCache` takes it. No
/// `Debug`: it would print the bytes.
#[derive(Clone)]
pub(crate) struct WarmForm {
    /// The skeleton's `.dat` file id.
    pub(crate) file_id: u32,
    /// Its runtime form (the geometry loop decodes the file again).
    pub(crate) form: Arc<RuntimeForm>,
    /// Its `0x0FA1`, `0x0FA6` and `0x0FA8` (`model::skeleton_of`).
    pub(crate) chunks: SkeletonChunks,
    /// Every additional animation file its merge expanded, with its
    /// `0x0FA1`.
    pub(crate) additional: Vec<(u32, Arc<[u8]>)>,
}

/// What a loader's cache drains ([`AgentWarmup::subscribe`]).
pub(crate) type WarmFeed = Receiver<WarmForm>;

/// What the worker is asked.
enum Request {
    /// Send everything finished, then everything finished later, here.
    Subscribe(Sender<WarmForm>),
    /// These appearance words' skeletons next, in this order.
    Prioritize(Vec<u32>),
}

/// The handle to the warm-up worker; clones share it. The worker runs while
/// any handle lives.
#[derive(Debug, Clone)]
pub struct AgentWarmup {
    requests: Sender<Request>,
    finished: Arc<AtomicBool>,
}

impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Subscribe(_) => f.write_str("Subscribe"),
            Self::Prioritize(words) => write!(f, "Prioritize({})", words.len()),
        }
    }
}

impl AgentWarmup {
    /// Starts the worker over the chain [`super::AgentLoader::
    /// open_container_then_legacy`] opens with the same arguments, opened on
    /// the worker (the caller never waits for the container): the same
    /// source, so the same forms.
    ///
    /// # Errors
    ///
    /// The thread would not start. A chain that will not open is logged by
    /// the worker, which then ends with nothing warmed.
    pub fn start_container_then_legacy(
        root: Option<&Path>,
        game_dat: Option<&Path>,
    ) -> std::io::Result<Self> {
        let (root, game_dat): (Option<PathBuf>, Option<PathBuf>) =
            (root.map(Path::to_path_buf), game_dat.map(Path::to_path_buf));
        let (requests, inbox) = std::sync::mpsc::channel();
        let finished = Arc::new(AtomicBool::new(false));
        let done = Arc::clone(&finished);
        std::thread::Builder::new()
            .name(THREAD_NAME.to_owned())
            .spawn(move || {
                match eden_store::bootstrap_container_then_legacy(
                    root.as_deref(),
                    game_dat.as_deref(),
                ) {
                    Ok(provisioning) => run(provisioning.source().as_ref(), &inbox, &done),
                    Err(error) => {
                        tracing::warn!(%error, "agent warm-up: the asset chain will not open");
                        done.store(true, Ordering::Release);
                    }
                }
            })?;
        Ok(Self { requests, finished })
    }

    /// The account's characters' skeletons next, in roster order (their
    /// appearance words, `CharacterCard::appearance_word`).
    pub fn prioritize(&self, appearance_words: Vec<u32>) {
        // A worker that ended (its chain would not open) has nothing to
        // reorder.
        let _ = self.requests.send(Request::Prioritize(appearance_words));
    }

    /// A feed of every skeleton finished so far and every one finished
    /// later; `None` when the worker has ended.
    pub(crate) fn subscribe(&self) -> Option<WarmFeed> {
        let (feed, receiver) = std::sync::mpsc::channel();
        self.requests.send(Request::Subscribe(feed)).ok()?;
        Some(receiver)
    }

    /// Whether every skeleton is finished (or the worker gave up): for a
    /// measurement that wants the warm state, never for the frame thread.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Acquire)
    }
}

/// The worker: warms every skeleton in queue order, answering requests
/// between files, then serves subscribers until every handle is gone.
fn run(source: &dyn AssetSource, inbox: &Receiver<Request>, finished: &AtomicBool) {
    let began = std::time::Instant::now();
    let data = fetch(source, COMPOSITE_DATA_FILE_ID)
        .ok()
        .and_then(|bytes| CompositeData::parse(&bytes).ok());
    let Some(data) = data else {
        tracing::warn!("agent warm-up: no composite data; nothing warmed");
        finished.store(true, Ordering::Release);
        return;
    };
    let mut queue = first_queue(cfg!(target_os = "android"), || every_skeleton(&data));
    let mut made: Vec<WarmForm> = Vec::new();
    let mut subscribers: Vec<Sender<WarmForm>> = Vec::new();
    loop {
        // Every request waiting; with the queue empty, wait for the next.
        let request = if queue.is_empty() {
            if !finished.swap(true, Ordering::AcqRel) {
                tracing::info!(
                    skeletons = made.len(),
                    ms = began.elapsed().as_millis(),
                    "agent warm-up: finished"
                );
            }
            match inbox.recv() {
                Ok(request) => Some(request),
                Err(_) => return,
            }
        } else {
            match inbox.try_recv() {
                Ok(request) => Some(request),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return,
            }
        };
        match request {
            Some(Request::Subscribe(feed)) => {
                if made.iter().all(|form| feed.send(form.clone()).is_ok()) {
                    subscribers.push(feed);
                }
                continue;
            }
            Some(Request::Prioritize(words)) => {
                let first: Vec<u32> = words
                    .into_iter()
                    .filter_map(|word| skeleton_file(&data, word))
                    .collect();
                // In roster order, ahead of the rest; one already warmed
                // is not queued again.
                queue.retain(|id| !first.contains(id));
                let mut ahead: Vec<u32> = Vec::new();
                for id in first {
                    if !ahead.contains(&id) && !made.iter().any(|form| form.file_id == id) {
                        ahead.push(id);
                    }
                }
                ahead.append(&mut queue);
                queue = ahead;
                continue;
            }
            None => {}
        }
        let file_id = queue.remove(0);
        let Some(form) = warm(source, file_id) else {
            continue;
        };
        subscribers.retain(|feed| feed.send(form.clone()).is_ok());
        made.push(form);
    }
}

/// One skeleton file, expanded with its merge kept; `None` (logged) when it
/// will not fetch or expand.
fn warm(source: &dyn AssetSource, file_id: u32) -> Option<WarmForm> {
    let began = std::time::Instant::now();
    let (form, kept) = match fetch_runtime_form_keeping(source, file_id) {
        Ok(expanded) => expanded,
        Err(error) => {
            tracing::debug!(file_id, %error, "agent warm-up: skeleton skipped");
            return None;
        }
    };
    let chunks = skeleton_of(file_id, Some(&form));
    let additional: Vec<(u32, Arc<[u8]>)> = kept
        .into_iter()
        .map(|(id, fa1)| (id, Arc::from(fa1)))
        .collect();
    tracing::debug!(
        file_id,
        additional = additional.len(),
        ms = began.elapsed().as_millis(),
        "agent warm-up: skeleton expanded"
    );
    Some(WarmForm {
        file_id,
        form: Arc::new(form),
        chunks,
        additional,
    })
}

/// What the worker warms before anyone asks: every player skeleton on the
/// desktop; nothing on Android, which warms only the professions present
/// (the account's characters, [`AgentWarmup::prioritize`]) and leaves the
/// rest to the loaders, so a phone does not hold all 20 (127 MB).
fn first_queue(android: bool, every: impl FnOnce() -> Vec<u32>) -> Vec<u32> {
    if android { Vec::new() } else { every() }
}

/// The skeleton file a bare body of `appearance_word` resolves to.
fn skeleton_file(data: &CompositeData, appearance_word: u32) -> Option<u32> {
    let model = resolve_dyed(data, appearance_word, &[], 0).ok()?;
    (model.skeleton.geometry != 0).then_some(model.skeleton.geometry)
}

/// Every player skeleton file: each `(race, profession, sex)`'s bare body,
/// first appearance first, without repeats.
fn every_skeleton(data: &CompositeData) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    let indices = |count: usize, first: u8| (first..).take(count.saturating_sub(first.into()));
    for profession in indices(CHAR_PROFESSIONS, FIRST_PROFESSION) {
        for sex in indices(CHAR_APPEARANCE_SEXES, 0) {
            for race in indices(CHAR_APPEARANCE_RACES, 0) {
                let (Some(profession), Some(sex), Some(race)) =
                    (Profession::new(profession), Sex::new(sex), Race::new(race))
                else {
                    continue;
                };
                let body = Appearance {
                    face_style: 0,
                    hair_colour: 0,
                    hair_style: 0,
                    profession,
                    race,
                    height: 0,
                    sex,
                    skin_colour: 0,
                };
                let file = body
                    .to_word()
                    .ok()
                    .and_then(|word| skeleton_file(data, word));
                if let Some(file) = file
                    && !out.contains(&file)
                {
                    out.push(file);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    /// Android warms nothing unasked (the account's characters come by
    /// `prioritize`); the desktop warms every player skeleton.
    #[test]
    fn android_warms_only_what_is_asked() {
        let every = || vec![10, 11, 12];
        assert_eq!(super::first_queue(true, every), Vec::<u32>::new());
        assert_eq!(super::first_queue(false, every), vec![10, 11, 12]);
    }
}
