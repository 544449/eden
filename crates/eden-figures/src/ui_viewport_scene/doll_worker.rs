//! The in-world paper dolls' workers: the Inventory and Armory dolls and the
//! posse dolls (each a game-view doll) are decoded and built off the
//! frame.
//!
//! A subject change (a dialog opening, an equipment change, a posse change)
//! means opening the whole archive, decoding the character and uploading it:
//! on the frame thread with blocking submits, 70–220 ms per doll in a debug
//! build, nine posse dolls in one frame (measured). Here the shared character
//! workers ([`super::workers`]), started at the first request, decode each
//! subject and build its scene (`eden_render::ui_viewport::SceneBuilder`:
//! uploads and pipelines too), several at once, and the frame puts a finished
//! scene in its slot. Until then a doll keeps its old scene, or shows nothing.
//!
//! One request per scene is live: a newer one supersedes it, queued or
//! arrived, so a burst of equipment changes builds what the last one wears.
//! A still picture (a shot page) waits for its scene instead
//! ([`DollWorker::wait_for_stills`]); the window never waits.
//!
//! The client builds its doll's model on the frame; this is Eden's.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eden_client::PregameLoader;
use eden_client::agent_model::ModelKey;
use eden_client::agent_model::link::Links;
use eden_render::RenderError;
use eden_render::ui_viewport::{BuiltScene, SceneBuilder, UiViewports};
use eden_ui::game::ViewportId;

use super::workers::{self, Workers};
use super::{
    BuiltDoll, BuiltPortrait, build_animated_portrait, build_model_doll, build_portrait,
    decode_subject,
};

/// How a scene frames its subject.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DollFraming {
    /// The Inventory / Armory doll: a player, turned and zoomed by its
    /// camera; the placeholder prism when it will not decode.
    Doll,
    /// A posse doll: any subject on the head camera; no scene when it will
    /// not decode.
    Portrait,
    /// The reward screen's model playing `sequence`
    /// (`super::reward_model`); no scene when it will not load.
    Reward {
        /// The model sequence set id.
        sequence: u32,
    },
    /// The cipher window's case playing `sequence` (none: standing), on
    /// the reward screen's path; no scene when it will not load.
    Cipher {
        /// The model sequence set id.
        sequence: Option<u32>,
    },
}

/// What a finished request built.
#[derive(Debug)]
pub enum DollBuilt {
    /// A [`DollFraming::Doll`] scene, for `Doll::show`.
    Doll(BuiltDoll),
    /// A [`DollFraming::Portrait`] scene, shown as it is (its subject's model
    /// did not load: a still).
    Portrait(BuiltScene),
    /// A [`DollFraming::Portrait`] scene that moves.
    AnimatedPortrait(BuiltPortrait),
    /// A [`DollFraming::Reward`] scene, for `RewardModel::show`.
    Reward(super::reward_model::BuiltReward),
    /// A portrait subject that did not decode: no scene.
    Nothing,
}

/// One finished request.
#[derive(Debug)]
pub struct Arrival {
    /// The scene, or the GPU condition that stopped it.
    pub built: Result<DollBuilt, RenderError>,
    /// The subject decoded (the placeholder or nothing otherwise).
    pub decoded: bool,
    /// Its decode and build times.
    pub decode: Duration,
    pub build: Duration,
}

/// A request as a worker sees it.
#[derive(Debug)]
struct Job {
    id: ViewportId,
    ticket: u64,
    key: ModelKey,
    framing: DollFraming,
    /// A [`DollFraming::Doll`]'s items in hand (its agent's links).
    links: Links,
}

/// A finished job.
#[derive(Debug)]
struct Done {
    id: ViewportId,
    ticket: u64,
    arrival: Arrival,
}

/// Opens the archive the dolls decode out of; `None` when none opens.
type Opener = fn(Option<&Path>) -> Option<PregameLoader>;

/// The auras a player doll's worn pieces' costume sets carry
/// (`CostumeSets::worn_auras`); none for any other subject.
fn doll_auras(kind: &eden_client::agent_model::AgentKind) -> Vec<u32> {
    let eden_client::agent_model::AgentKind::Player { worn, .. } = kind else {
        return Vec::new();
    };
    eden_base::armory_view::costume_sets().worn_auras(worn.iter().map(|w| u32::from(w.item_id)))
}

/// Eden's container first, the archive behind it, either alone; no network.
fn open_archive(archive: Option<&Path>) -> Option<PregameLoader> {
    workers::open(archive.map(Path::to_path_buf))()
}

/// How long a still picture waits for one doll.
const STILL_WAIT: Duration = Duration::from_secs(30);

/// Which request is live per scene, and what arrived for it: apart from the
/// workers, so its rules are tested without them.
#[derive(Debug, Default)]
struct Book {
    next: u64,
    /// The live request's ticket, by scene.
    live: BTreeMap<ViewportId, u64>,
    /// Scenes whose live request has not arrived.
    pending: BTreeSet<ViewportId>,
    /// Arrivals not yet taken, the live request's only.
    arrived: BTreeMap<ViewportId, Arrival>,
}

impl Book {
    /// A new live request for `id`: its ticket. Anything older for `id`,
    /// arrived or not, is superseded.
    fn ask(&mut self, id: ViewportId) -> u64 {
        self.next = self.next.wrapping_add(1);
        self.live.insert(id, self.next);
        self.pending.insert(id);
        self.arrived.remove(&id);
        self.next
    }

    /// `id` is no longer wanted: whatever arrives for it is dropped.
    fn forget(&mut self, id: ViewportId) {
        self.live.remove(&id);
        self.pending.remove(&id);
        self.arrived.remove(&id);
    }

    /// Keeps `done` if it answers its scene's live request.
    fn arrive(&mut self, done: Done) {
        if self.live.get(&done.id) == Some(&done.ticket) && self.pending.remove(&done.id) {
            self.arrived.insert(done.id, done.arrival);
        }
    }

    /// Nothing more will arrive: every pending request is dropped.
    fn abandon(&mut self) {
        self.pending.clear();
    }
}

/// The dolls' workers ([module docs](self)).
#[derive(Debug)]
pub struct DollWorker {
    /// The retail archive (`EDEN_GAME_DAT`) behind Eden's container.
    archive: Option<PathBuf>,
    open: Opener,
    workers: Option<Workers<Job, Done>>,
    book: Book,
    /// A shot is running: [`Self::take`] waits for a pending scene.
    still: bool,
}

impl Default for DollWorker {
    fn default() -> Self {
        Self::new(eden_base::profile::game_dat(), open_archive)
    }
}

impl DollWorker {
    pub fn new(archive: Option<PathBuf>, open: Opener) -> Self {
        Self {
            archive,
            open,
            workers: None,
            book: Book::default(),
            still: false,
        }
    }

    /// From now on every [`Self::take`] waits for its scene: a still
    /// picture (a shot page) shows the doll, not the scene before it.
    pub fn wait_for_stills(&mut self) {
        self.still = true;
    }

    /// The renderer was lost: the workers, which build on its device, stop
    /// and everything asked or built is dropped. The next request starts them
    /// on the new renderer.
    pub fn new_renderer(&mut self) {
        self.workers = None;
        self.book = Book::default();
    }

    /// Asks for `key` (a kind, a player's cape) framed as `framing` in
    /// scene `id`, superseding any earlier request for `id`; the workers
    /// start at the first request.
    pub fn request(
        &mut self,
        viewports: &UiViewports,
        id: ViewportId,
        key: impl Into<ModelKey>,
        framing: DollFraming,
    ) {
        self.request_holding(viewports, id, key, framing, Links::default());
    }

    /// [`Self::request`] for a doll holding `links`' items (its
    /// agent's weapons, the doll's item slots 0 and 1).
    pub fn request_holding(
        &mut self,
        viewports: &UiViewports,
        id: ViewportId,
        key: impl Into<ModelKey>,
        framing: DollFraming,
        links: Links,
    ) {
        // Workers that ended (a panic) are found out here, and replaced.
        self.receive(None);
        let ticket = self.book.ask(id);
        let job = Job {
            id,
            ticket,
            key: key.into(),
            framing,
            links,
        };
        if self.workers.is_none() {
            self.workers = self.start(viewports.scene_builder());
        }
        match &self.workers {
            Some(workers) => workers.edit(|queue| enqueue(queue, job)),
            None => self.book.abandon(),
        }
    }

    /// Scene `id` is no longer wanted; a waiting request is taken back,
    /// one in hand is dropped when it arrives.
    pub fn forget(&mut self, id: ViewportId) {
        self.book.forget(id);
        if let Some(workers) = &self.workers {
            workers.edit(|queue| queue.retain(|job| job.id != id));
        }
    }

    /// What arrived for scene `id`'s live request, once. Under
    /// [`Self::wait_for_stills`] it waits for a pending one.
    pub fn take(&mut self, id: ViewportId) -> Option<Arrival> {
        self.receive(self.still.then_some(id));
        self.book.arrived.remove(&id)
    }

    /// Takes every finished job; with `wait`, until that scene's arrives or
    /// nothing more can.
    fn receive(&mut self, wait: Option<ViewportId>) {
        let Some(workers) = self.workers.as_ref() else {
            self.book.abandon();
            return;
        };
        loop {
            let waiting = wait.is_some_and(|id| self.book.pending.contains(&id));
            let next = workers.answer(waiting.then_some(STILL_WAIT));
            match next {
                Ok(done) => self.book.arrive(done),
                Err(ended) => {
                    if ended || waiting {
                        if !self.book.pending.is_empty() {
                            eden_base::report::ui_demo_report(&format_args!(
                                "dolls: the workers stopped answering; {} doll(s) keep their old scene",
                                self.book.pending.len()
                            ));
                        }
                        self.book.abandon();
                    }
                    if ended {
                        self.workers = None;
                    }
                    return;
                }
            }
        }
    }

    fn start(&self, builder: SceneBuilder) -> Option<Workers<Job, Done>> {
        let (open, archive) = (self.open, self.archive.clone());
        Workers::start(
            "doll-worker",
            workers::count(),
            move || open(archive.as_deref()),
            move |loader, job: Job, _| {
                Some(Done {
                    id: job.id,
                    ticket: job.ticket,
                    arrival: build(&builder, loader, &job),
                })
            },
        )
    }
}

/// `job` joins the queue; a queued job for the same scene is dropped (the
/// newer one supersedes it).
fn enqueue(queue: &mut VecDeque<Job>, job: Job) {
    queue.retain(|queued| queued.id != job.id);
    queue.push_back(job);
}

/// Decodes `job`'s subject out of `loader` and builds its scene.
#[allow(
    clippy::too_many_lines,
    reason = "one decode pass per subject kind, auras included"
)]
fn build(builder: &SceneBuilder, loader: Option<&PregameLoader>, job: &Job) -> Arrival {
    let began = Instant::now();
    // Either framing draws a hero's monster composite too.
    // The Inventory / Armory doll loads as the world does, so its parts draw
    // with the world's states, and so does a portrait.
    let (built, decoded, decode) = match job.framing {
        DollFraming::Doll => {
            let model = loader.and_then(|loader| match loader.agent_model(&job.key) {
                Ok(model) => Some(model),
                Err(error) => {
                    eden_base::report::ui_demo_report(&format_args!(
                        "doll: the subject did not load: {error}"
                    ));
                    None
                }
            });
            // Each item in hand, as the world loads a linked one.
            let mut link_models: Vec<(ModelKey, eden_client::agent_model::AgentModel)> = Vec::new();
            if let Some(loader) = loader.filter(|_| model.is_some()) {
                for (_, item) in super::doll_motion::drawn_links(&job.links) {
                    let key = super::doll_motion::link_key(&item);
                    if link_models.iter().any(|(k, _)| *k == key) {
                        continue;
                    }
                    match loader.agent_model(&key) {
                        Ok(model) => link_models.push((key, model)),
                        Err(error) => eden_base::report::ui_demo_report(&format_args!(
                            "doll: item model {:#x} did not load: {error}",
                            item.file_id
                        )),
                    }
                }
            }
            // Its costume pieces' auras (**OURS**, `doll_motion`'s module
            // docs), their models as the world's aura ghosts load (the aura
            // table's file as an NPC model).
            let mut aura_models = Vec::new();
            if let Some(loader) = loader.filter(|_| model.is_some()) {
                for aura in doll_auras(&job.key.kind) {
                    let Some(file) = crate::doll_draw::aura_link::aura_file(aura) else {
                        continue;
                    };
                    let key = ModelKey::from(eden_client::agent_model::AgentKind::Npc {
                        model_file_id: file,
                    });
                    match loader.agent_model(&key) {
                        Ok(model) => aura_models.push((file, model)),
                        Err(error) => eden_base::report::ui_demo_report(&format_args!(
                            "doll: aura {aura} model {file} did not load: {error}"
                        )),
                    }
                }
            }
            let decode = began.elapsed();
            // A player stands at its appearance height (Body Scale).
            let scale = super::key_scale(&job.key);
            let decoded = model.is_some();
            let built = build_model_doll(
                builder,
                model.map(|m| (job.key.clone(), m)),
                (&job.links, link_models),
                aura_models,
                scale,
            )
            .map(DollBuilt::Doll);
            (built, decoded, decode)
        }
        DollFraming::Portrait => {
            // Either framing draws a hero's monster composite too. The model,
            // which moves; the pregame geometry (a still) only when the model
            // will not load.
            let model = loader.and_then(|loader| match loader.agent_model(&job.key) {
                Ok(model) => Some(model),
                Err(error) => {
                    eden_base::report::ui_demo_report(&format_args!(
                        "posse doll: the model did not load (a still): {error}"
                    ));
                    None
                }
            });
            let character = loader
                .filter(|_| model.is_none())
                .and_then(|loader| decode_subject(loader, &job.key.kind));
            let decode = began.elapsed();
            let decoded = model.is_some() || character.is_some();
            let built = match (model, character.as_ref()) {
                (Some(model), _) => build_animated_portrait(builder, (job.key.clone(), model))
                    .map(DollBuilt::AnimatedPortrait),
                (None, Some(character)) => {
                    build_portrait(builder, character).map(DollBuilt::Portrait)
                }
                (None, None) => Ok(DollBuilt::Nothing),
            };
            (built, decoded, decode)
        }
        DollFraming::Reward { .. } | DollFraming::Cipher { .. } => {
            let (sequence, stage) = match job.framing {
                DollFraming::Cipher { sequence } => (sequence, super::reward_model::Stage::Cipher),
                DollFraming::Reward { sequence } => {
                    (Some(sequence), super::reward_model::Stage::Reward)
                }
                _ => (None, super::reward_model::Stage::Reward),
            };
            let model = loader.and_then(|loader| match loader.agent_model(&job.key) {
                Ok(model) => Some(model),
                Err(error) => {
                    eden_base::report::ui_demo_report(&format_args!(
                        "{stage:?} model: the model did not load: {error}"
                    ));
                    None
                }
            });
            let decode = began.elapsed();
            let decoded = model.is_some();
            let built = match model {
                Some(model) => super::reward_model::build_reward(
                    builder,
                    (job.key.clone(), model),
                    sequence,
                    stage,
                )
                .map(DollBuilt::Reward),
                None => Ok(DollBuilt::Nothing),
            };
            (built, decoded, decode)
        }
    };
    Arrival {
        built,
        decoded,
        decode,
        build: began.elapsed().saturating_sub(decode),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eden_client::agent_model::AgentKind;

    const A: ViewportId = ViewportId(1);
    const B: ViewportId = ViewportId(2);

    fn arrival() -> Arrival {
        Arrival {
            built: Ok(DollBuilt::Nothing),
            decoded: false,
            decode: Duration::ZERO,
            build: Duration::ZERO,
        }
    }

    fn done(id: ViewportId, ticket: u64) -> Done {
        Done {
            id,
            ticket,
            arrival: arrival(),
        }
    }

    fn job(id: ViewportId, ticket: u64) -> Job {
        Job {
            id,
            ticket,
            key: AgentKind::Npc { model_file_id: 0 }.into(),
            framing: DollFraming::Portrait,
            links: Links::default(),
        }
    }

    /// A newer request supersedes an older one for the same scene, whether
    /// the older arrives first or after; a forgotten scene takes nothing.
    #[test]
    fn only_a_scenes_live_request_arrives() {
        let mut book = Book::default();
        let old = book.ask(A);
        let new = book.ask(A);
        book.arrive(done(A, old));
        assert!(book.arrived.is_empty(), "the superseded one is dropped");
        assert!(book.pending.contains(&A));
        book.arrive(done(A, new));
        assert!(book.arrived.contains_key(&A));
        assert!(book.pending.is_empty());
        book.arrive(done(A, new));
        assert_eq!(book.arrived.len(), 1, "answered once");

        let b = book.ask(B);
        book.forget(B);
        book.arrive(done(B, b));
        assert!(!book.arrived.contains_key(&B), "forgotten");
        // A new request drops an arrival not yet taken.
        book.ask(A);
        assert!(!book.arrived.contains_key(&A));
    }

    /// A queued job for a scene is replaced by its newer one, which goes to
    /// the back; other scenes keep their order.
    #[test]
    fn the_queue_keeps_the_newest_job_per_scene() {
        let mut queue = VecDeque::new();
        enqueue(&mut queue, job(A, 1));
        enqueue(&mut queue, job(B, 2));
        enqueue(&mut queue, job(A, 3));
        let order: Vec<(ViewportId, u64)> = queue.iter().map(|j| (j.id, j.ticket)).collect();
        assert_eq!(order, [(B, 2), (A, 3)]);
    }

    /// The worker end to end on a device, without an archive: a doll is
    /// the placeholder scene, a portrait nothing; the frame thread only
    /// asks and takes. A still waits; a newer request wins.
    #[test]
    fn the_worker_builds_off_the_frame_and_a_still_waits() {
        let Some(mut ui) = eden_mapdraw::gpu_test::or_skip("the doll worker", || {
            eden_render::OffscreenUi::headless_with_viewports([64, 64])
        }) else {
            return;
        };
        let Some(viewports) = ui.viewports() else {
            panic!("an offscreen UI with viewports has viewports");
        };
        let mut worker = DollWorker::new(None, |_| None);
        worker.wait_for_stills();
        let player = AgentKind::Player {
            appearance: 0,
            worn: Vec::new(),
        };
        worker.request(viewports, A, player.clone(), DollFraming::Doll);
        worker.request(viewports, B, player.clone(), DollFraming::Portrait);
        let a = worker.take(A).expect("a still waits for its doll");
        assert!(!a.decoded);
        assert!(matches!(a.built, Ok(DollBuilt::Doll(_))), "the placeholder");
        let b = worker.take(B).expect("and for its portrait");
        assert!(matches!(b.built, Ok(DollBuilt::Nothing)));
        assert!(worker.take(A).is_none(), "taken once");

        worker.request(viewports, A, player.clone(), DollFraming::Portrait);
        worker.request(viewports, A, player, DollFraming::Doll);
        let a = worker.take(A).expect("the newest");
        assert!(matches!(a.built, Ok(DollBuilt::Doll(_))));
        assert!(worker.book.pending.is_empty());
    }

    /// Workers that a panic ended are replaced at the next request, which is
    /// answered. Fails when the request does not look for it: the job waits in
    /// a queue nobody reads.
    #[test]
    fn a_request_after_a_panic_is_answered() {
        use std::sync::atomic::{AtomicBool, Ordering};
        static PANICKED: AtomicBool = AtomicBool::new(false);
        let Some(mut ui) = eden_mapdraw::gpu_test::or_skip("the doll worker", || {
            eden_render::OffscreenUi::headless_with_viewports([64, 64])
        }) else {
            return;
        };
        let viewports = ui.viewports().expect("viewports");
        let mut worker = DollWorker::new(None, |_| {
            assert!(
                PANICKED.swap(true, Ordering::Relaxed),
                "the panic this test asks for"
            );
            None
        });
        worker.wait_for_stills();
        let npc = AgentKind::Npc { model_file_id: 0 };
        worker.request(viewports, A, npc.clone(), DollFraming::Doll);
        let workers = worker.workers.as_ref().expect("workers");
        assert!(matches!(workers.answer(Some(STILL_WAIT)), Err(true)));
        worker.request(viewports, B, npc, DollFraming::Doll);
        assert!(worker.take(B).is_some(), "answered by new workers");
    }

    /// A scene forgotten while its request waits: the request is taken back.
    #[test]
    fn a_forgotten_scene_leaves_the_queue() {
        let mut worker = DollWorker::new(None, |_| None);
        // One worker, which holds its first job until it is told to stop.
        let workers = Workers::start(
            "test",
            1,
            || None,
            |_, _: Job, stop| {
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    std::thread::yield_now();
                }
                None
            },
        )
        .expect("a thread");
        workers.edit(|queue| queue.push_back(job(ViewportId(9), 1)));
        while workers.edit(|queue| !queue.is_empty()) {
            std::thread::yield_now();
        }
        workers.edit(|queue| queue.extend([job(A, 2), job(B, 3)]));
        worker.workers = Some(workers);
        worker.forget(A);
        let left = worker.workers.as_ref().expect("workers");
        let left: Vec<ViewportId> = left.edit(|queue| queue.iter().map(|j| j.id).collect());
        assert_eq!(left, [B]);
    }

    /// A hero's portrait subject is its `115` row's monster composite:
    /// hero 4 names `0x3f4b` and `0x3bd21`. Over the retail archive the
    /// worker's portrait decode (`decode_subject`) turns that into drawable
    /// parts. `EDEN_GAME_DAT=<archive> cargo test -p eden-cli -- --ignored
    /// a_heros_115_row_decodes`.
    #[test]
    #[ignore = "requires the real Gw.dat (EDEN_GAME_DAT)"]
    fn a_heros_115_row_decodes_as_a_portrait_subject() {
        let Some(path) = std::env::var_os("EDEN_GAME_DAT").map(PathBuf::from) else {
            let required =
                std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_some_and(|value| value == "1");
            assert!(
                !required,
                "EDEN_REQUIRE_GAME_DAT=1 but EDEN_GAME_DAT is unset"
            );
            println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT");
            return;
        };
        let loader = open_archive(Some(&path)).expect("the archive opens");
        let kind = eden_client::party::hero_doll_kind(0x3f4b, 0x3_bd21).expect("a model file");
        let geometry = decode_subject(&loader, &kind);
        let model_alone = decode_subject(
            &loader,
            &AgentKind::Npc {
                model_file_id: 0x3f4b,
            },
        );
        println!(
            "composite: {:?} parts; 0x3f4b alone: {:?} parts",
            geometry.as_ref().map(eden_client::CharacterGeometry::len),
            model_alone
                .as_ref()
                .map(eden_client::CharacterGeometry::len)
        );
        assert!(geometry.is_some_and(|g| !g.is_empty()), "the hero decodes");
    }
}
