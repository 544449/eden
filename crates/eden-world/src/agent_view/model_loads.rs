//! Agent models decoded off the frame thread.
//!
//! A new model kind in view (an NPC type, an armour set, an equipment change)
//! costs skeleton, geometry, textures and the composite atlas, ~5-30 ms each
//! and ~200 ms for a 30-agent crowd's first frame, too much for the frame
//! thread inside `Live::sync`. In the window ([`ModelLoads::background`])
//! one worker decodes them in arrival order and the frame takes at most
//! [`READY_PER_FRAME`] finished models, whose agents spawn then: the client
//! links no model before the model's preload is ready either. Shots and tests keep
//! the synchronous load, so a shot's first frame draws every agent;
//! [`AGENT_LOADS_ENV`] overrides either way.

use std::sync::{Arc, mpsc};

use eden_client::agent_model::{AgentLoader, AgentModel, AgentModelError, ModelKey};

/// Finished models one frame takes (their upload on the frame thread: p50
/// 0.2 ms since the textures are queued into the frame, up to ~10 ms when a
/// new device memory block is allocated). `Eden
/// choice:` the rest wait a frame.
const READY_PER_FRAME: usize = 1;

/// `EDEN_AGENT_LOADS=frame|background`: where new agent models load, over
/// the default (the window: `background`; shots: `frame`). The A/B, and a
/// headless run of the window's path.
pub(crate) const AGENT_LOADS_ENV: &str = "EDEN_AGENT_LOADS";

/// [`AGENT_LOADS_ENV`]: `Some(true)` background, `Some(false)` the frame
/// thread, `None` (unset or another value) the caller's default.
fn forced() -> Option<bool> {
    static FORCED: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    *FORCED.get_or_init(|| match std::env::var(AGENT_LOADS_ENV).ok()?.trim() {
        "background" => Some(true),
        "frame" => Some(false),
        _ => None,
    })
}

/// What the worker loads models from: [`AgentLoader`] (a test's own source
/// in `tests`).
pub(super) trait ModelSource: Send + Sync + 'static {
    /// One model, as [`AgentLoader::load_key`].
    fn load_model(&self, key: &ModelKey) -> Result<AgentModel, AgentModelError>;
}

impl ModelSource for AgentLoader {
    fn load_model(&self, key: &ModelKey) -> Result<AgentModel, AgentModelError> {
        let model = self.load_key(key)?;
        // The block textures its upload expands to RGBA8 (a short chain),
        // expanded here: on the frame thread they were most of the upload.
        for texture in model.textures() {
            eden_mapdraw::scene_texture::expand_for_upload(texture);
        }
        Ok(model)
    }
}

/// One finished load.
type Loaded = (ModelKey, Result<AgentModel, AgentModelError>);

/// The worker's two ends.
#[derive(Debug)]
struct Worker {
    jobs: mpsc::Sender<ModelKey>,
    done: mpsc::Receiver<Loaded>,
}

/// The agent models loading in the background, and those finished.
#[derive(Debug, Default)]
pub(super) struct ModelLoads {
    /// Load in the background (the window); `false` loads in [`Self::take`].
    pub(super) background: bool,
    worker: Option<Worker>,
    /// Kinds sent to the worker and not back yet.
    pending: Vec<ModelKey>,
    /// Kinds back from the worker, not taken yet.
    ready: Vec<Loaded>,
    /// Finished models taken since the last [`Self::poll`].
    taken: usize,
    /// Kinds sent to the worker and then loaded on the frame
    /// thread ([`Self::take_now`]): their worker copy is dropped.
    dropped: Vec<ModelKey>,
}

impl ModelLoads {
    /// The frame's start: collects what the worker finished.
    pub(super) fn poll(&mut self) {
        self.taken = 0;
        let Some(worker) = self.worker.as_ref() else {
            return;
        };
        loop {
            match worker.done.try_recv() {
                Ok((kind, model)) => {
                    self.pending.retain(|held| *held != kind);
                    // Already loaded on the frame thread.
                    if let Some(at) = self.dropped.iter().position(|held| *held == kind) {
                        self.dropped.swap_remove(at);
                        continue;
                    }
                    self.ready.push((kind, model));
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    // The worker died (a model that panicked): what it held
                    // loads on the frame thread from now on, not never.
                    self.worker = None;
                    self.background = false;
                    self.pending.clear();
                    self.dropped.clear();
                    break;
                }
            }
        }
    }

    /// Whether new models load on the worker (the window, or
    /// [`AGENT_LOADS_ENV`]), so an agent can be seen before its model is in.
    pub(super) fn in_background(&self) -> bool {
        forced().unwrap_or(self.background)
    }

    /// `kind`'s model on the frame thread, now: the worker's copy
    /// if it is back, else loaded here (a copy still in flight is dropped
    /// when it comes). For the local player, whose agent the client builds
    /// with its model, so the follow camera starts on its height.
    pub(super) fn take_now<S: ModelSource>(
        &mut self,
        loader: &Arc<S>,
        kind: &ModelKey,
    ) -> Result<AgentModel, AgentModelError> {
        if let Some(at) = self.ready.iter().position(|(held, _)| held == kind) {
            return self.ready.swap_remove(at).1;
        }
        if let Some(at) = self.pending.iter().position(|held| held == kind) {
            self.pending.swap_remove(at);
            self.dropped.push(kind.clone());
        }
        loader.load_model(kind)
    }

    /// `kind`'s model for `AgentScene::sync_ready`: loaded now when not
    /// [`Self::background`]; else finished (within this frame's
    /// [`READY_PER_FRAME`]), or `None` while it loads (sent to the worker
    /// once).
    pub(super) fn take<S: ModelSource>(
        &mut self,
        loader: &Arc<S>,
        kind: &ModelKey,
    ) -> Option<Result<AgentModel, AgentModelError>> {
        if !forced().unwrap_or(self.background) {
            return Some(loader.load_model(kind));
        }
        if let Some(at) = self.ready.iter().position(|(held, _)| held == kind) {
            if self.taken >= READY_PER_FRAME {
                return None;
            }
            self.taken = self.taken.saturating_add(1);
            return Some(self.ready.swap_remove(at).1);
        }
        if self.pending.contains(kind) {
            return None;
        }
        let Some(worker) = self.worker(loader) else {
            // No thread: load here, as before.
            return Some(loader.load_model(kind));
        };
        if worker.jobs.send(kind.clone()).is_err() {
            return Some(loader.load_model(kind));
        }
        self.pending.push(kind.clone());
        None
    }

    /// The worker, started on first use; `None` if no thread starts.
    fn worker<S: ModelSource>(&mut self, loader: &Arc<S>) -> Option<&Worker> {
        if self.worker.is_none() {
            let (jobs, queue) = mpsc::channel::<ModelKey>();
            let (finished, done) = mpsc::channel::<Loaded>();
            let loader = Arc::clone(loader);
            let spawned = std::thread::Builder::new()
                .name("agent-models".to_owned())
                .spawn(move || {
                    eden_render::profile::thread_name("agent-models");
                    // Ends when the map's agents (the sender) go.
                    while let Ok(kind) = queue.recv() {
                        let model = loader.load_model(&kind);
                        if finished.send((kind, model)).is_err() {
                            break;
                        }
                    }
                });
            match spawned {
                Ok(_) => self.worker = Some(Worker { jobs, done }),
                Err(error) => {
                    eden_base::report(&format_args!(
                        "agent models: no loading thread ({error}); loading on the frame thread"
                    ));
                    self.background = false;
                }
            }
        }
        self.worker.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use eden_client::agent_model::{AgentKind, AgentModel, AgentModelError, ModelKey};

    use super::{ModelLoads, ModelSource, READY_PER_FRAME};

    /// Refuses every kind (`Empty`), counting the loads.
    #[derive(Default)]
    struct Counting(AtomicUsize);

    impl ModelSource for Counting {
        fn load_model(&self, _: &ModelKey) -> Result<AgentModel, AgentModelError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Err(AgentModelError::Empty)
        }
    }

    fn npc(model_file_id: u32) -> ModelKey {
        AgentKind::Npc { model_file_id }.into()
    }

    /// A worker that died with kinds still sent hands them back: nothing
    /// stays pending (those agents would never spawn) and the frame thread
    /// loads from then on. **Fails if** the disconnect goes unnoticed.
    #[test]
    fn a_dead_worker_hands_its_kinds_to_the_frame() {
        let (jobs, _queue) = std::sync::mpsc::channel();
        let (finished, done) = std::sync::mpsc::channel();
        drop(finished);
        let mut loads = ModelLoads {
            background: true,
            worker: Some(super::Worker { jobs, done }),
            ..ModelLoads::default()
        };
        loads.pending.push(npc(5));
        loads.poll();
        let none: [eden_client::agent_model::ModelKey; 0] = [];
        assert_eq!(loads.pending, none);
        assert!(loads.worker.is_none());
        assert!(!loads.background, "the frame thread loads now");
    }

    /// Polls until `kinds` are all back from the worker, at most ~5 s.
    fn settle(loads: &mut ModelLoads, source: &Counting, kinds: usize) {
        for _ in 0..500 {
            if source.0.load(Ordering::SeqCst) >= kinds {
                std::thread::sleep(std::time::Duration::from_millis(10));
                loads.poll();
                if loads.pending.is_empty() {
                    return;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the worker never finished");
    }

    /// Fails when the window path loads on the calling thread, a kind is sent
    /// twice, or a frame takes past its budget. A counting source, no retail
    /// data.
    #[test]
    fn the_window_loads_each_kind_once_off_the_frame_and_takes_a_few_per_frame() {
        let source = Arc::new(Counting::default());
        let mut loads = ModelLoads {
            background: true,
            ..ModelLoads::default()
        };
        let kinds: Vec<ModelKey> = (0..3).map(|k| npc(1000 + k)).collect();
        loads.poll();
        for kind in &kinds {
            assert!(loads.take(&source, kind).is_none(), "loading: not yet");
            assert!(
                loads.take(&source, kind).is_none(),
                "asked again: still loading"
            );
        }
        settle(&mut loads, &source, kinds.len());
        assert_eq!(
            source.0.load(Ordering::SeqCst),
            kinds.len(),
            "each kind once"
        );
        let taken = kinds
            .iter()
            .filter(|kind| loads.take(&source, kind).is_some())
            .count();
        assert_eq!(taken, READY_PER_FRAME, "one frame's budget");
        let mut frames = 1;
        let mut total = taken;
        while total < kinds.len() && frames <= kinds.len() {
            loads.poll();
            total += kinds
                .iter()
                .filter(|kind| loads.take(&source, kind).is_some())
                .count();
            frames += 1;
        }
        assert_eq!(total, kinds.len(), "each finished model taken once");
        assert_eq!(
            frames,
            kinds.len().div_ceil(READY_PER_FRAME),
            "the later frames take the rest"
        );
    }

    /// Fails when a shot (not `background`) waits a frame for its model.
    #[test]
    fn a_shot_loads_in_the_call() {
        let source = Arc::new(Counting::default());
        let mut loads = ModelLoads::default();
        assert!(matches!(
            loads.take(&source, &npc(7)),
            Some(Err(AgentModelError::Empty))
        ));
        assert_eq!(source.0.load(Ordering::SeqCst), 1);
    }

    /// The player's model taken now in the window: loaded in the
    /// call even while its worker copy is in flight, and that copy, when it
    /// comes back, is dropped rather than kept ready forever.
    ///
    /// Fails when `take_now` waits for the worker or the late copy lands in
    /// `ready`.
    #[test]
    fn the_players_model_is_taken_now_and_its_worker_copy_dropped() {
        let source = Arc::new(Counting::default());
        let mut loads = ModelLoads {
            background: true,
            ..ModelLoads::default()
        };
        let player = npc(42);
        assert!(loads.take(&source, &player).is_none(), "sent to the worker");
        assert!(matches!(
            loads.take_now(&source, &player),
            Err(AgentModelError::Empty)
        ));
        assert!(loads.pending.is_empty(), "nothing pending");
        settle(&mut loads, &source, 2);
        assert!(loads.ready.is_empty() && loads.dropped.is_empty());
    }
}
