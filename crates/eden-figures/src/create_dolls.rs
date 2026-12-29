//! The character-creation dolls: the Sex cards and the Appearance picks' faces,
//! each a look rendered into its creation scene's target
//! (`char_create::create_scene`).
//!
//! | Kind | Target | Camera | Under it |
//! |---|---|---|---|
//! | Sex card | 256 × 512 (the sex frame's render targets) | [`sex_card_camera`] (the sex frame's prepare) | the sex's background, `fileId 164467` / `164465` |
//! | Face | 128² ([`CARD_TEXELS`]) | the character-select card's ([`card_camera`]) | nothing: the pick's face art shows through |
//!
//! The sex frame takes the model's action point `0x8ebf` as `P`; eye `P + (0,
//! 67.06707, 1.401402)`, target `P + (0, 0, 0.700701)`, up `(0, 0, −1)`; a
//! frustum of `(−f, −2f)–(f, 2f)` at zFar 1000, `f = tan(0.1563035) × 1000`: 1:
//! 2, the target's aspect; then the target, a depth clear, the character and
//! the background quad.
//!
//! `P` is the skeleton's point `0x8ebf` in the rest pose the parts are drawn
//! in (`CharacterGeometry::action_point`; the client's model is animated),
//! or the origin when the model has none, as the client's.
//!
//! # The cache — Eden's
//!
//! The client renders each face into the UI every frame. Eden builds each
//! doll once off the frame (a decode and a pipeline: 80–600 ms) and keeps
//! it by look, so a pick revisited, a pick re-expanded or a sex card shown
//! again costs nothing: a few threads ([`workers`]) build the shown dolls
//! first and the prefetched ones (`CharCreateScreen::prefetch_dolls`) behind
//! them; at most [`CACHE_CAP`] unshown dolls are kept, the oldest dropped
//! first.
//!
//! A built doll is a still picture: the worker drops its scene (and the
//! scene's geometry pages) once it is rendered, so a kept doll holds its
//! target image ([`image_bytes`]) and nothing it was built from.
//!
//! A face is keyed by its look, not its pick: the build does not read the
//! pick. Each frame publishes what it asks for; when that changes, every
//! job still waiting is taken back unbuilt and what is wanted now is sent
//! again, so a burst of clicks builds what the last one shows, not each
//! one's. Leaving creation drops every doll and stops the workers with their
//! open archive.
//!
//! The bookkeeping is [`DollBook`]'s, apart from the GPU calls, which
//! [`CreateDolls`] makes.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use eden_client::agent_model::{AgentKind, AgentModel, ModelKey};
use eden_client::ui_art::UiImage;
use eden_client::{CharacterCard, PregameLoader};
use eden_render::UiTextureId;
use eden_render::ui_viewport::{BuiltTarget, TargetBackground, TargetBuilder, UiViewports};
use eden_render::{RenderError, SceneCamera, ScenePose, Subject};
use eden_ui::game::GameSceneTexture;
use eden_ui::game::screens::char_create::pages::SEX_BACKGROUND;
use eden_ui::game::screens::char_create::{
    CREATE_SCENE_BASE, CreateDoll, DollKind, SEX_CARD_TEXELS,
};
use eden_ui::game::viewport::{CARD_TEXELS, card_index, card_scene};
use egui::epaint::TextureId;

use crate::pregame_scene::GAME_UP;
use crate::ui_viewport_scene::{
    CARD_POINT, DollCamera, card_camera, fit_texels, load_character, workers,
};

/// The Sex card: the eye's offset from point `0x8ebf` (on `+Y`, the side the
/// character faces; −Z is up).
pub const SEX_EYE_OFFSET: [f32; 3] = [0.0, 67.067_07, 1.401_402];
/// The Sex card: the target's drop below the point (`+0.700701` on `z`).
pub const SEX_TARGET_DROP: f32 = 0.700_701;
/// The Sex card: the frustum's horizontal half angle, `tan(0.1563035)`.
pub const SEX_HALF_FOV_X: f32 = 0.156_303_5;
/// The frustum's half height over its half width.
const SEX_ASPECT: f32 = 2.0;
/// The Sex card's model point (0x8ebf).
pub const SEX_POINT: u32 = 0x8ebf;
/// `P` when the model has no such point: zero, as the client's.
const SEX_POINT_FALLBACK: [f32; 3] = [0.0, 0.0, 0.0];
/// Unshown dolls kept, by look: Eden's (four picks of up to 16 faces).
pub const CACHE_CAP: usize = 80;
/// How long a waiting [`CreateDolls::sync`] waits for one doll.
pub const WAIT_PER_DOLL: Duration = Duration::from_secs(30);
/// A face's target colour under the character: none.
const FACE_CLEAR: [f32; 4] = [0.0, 0.0, 0.0, 0.0];
/// Bytes a texel of a doll's target (`eden_render`'s `OFFSCREEN_FORMAT`).
pub const RGBA8_BYTES: usize = 4;
/// A Sex card's colour when its background art is not available. Eden's.
const SEX_FALLBACK_COLOUR: [f32; 4] = [0.16, 0.16, 0.18, 1.0];

/// The vertical field of view of the Sex card's frustum.
pub fn sex_fov_y() -> f32 {
    2.0 * (SEX_ASPECT * SEX_HALF_FOV_X.tan()).atan()
}

/// The Sex card's camera on the model's point [`SEX_POINT`] (`None`: the model
/// has none): eye, target and the vertical fov.
pub fn sex_card_camera(point: Option<[f32; 3]>) -> (ScenePose, f32) {
    let p = point.unwrap_or(SEX_POINT_FALLBACK);
    let eye = [
        p[0] + SEX_EYE_OFFSET[0],
        p[1] + SEX_EYE_OFFSET[1],
        p[2] + SEX_EYE_OFFSET[2],
    ];
    let target = [p[0], p[1], p[2] + SEX_TARGET_DROP];
    (ScenePose { eye, target }, sex_fov_y())
}

/// How a doll is drawn, as far as its build reads it: a face's pick is not,
/// so a look asked by two picks is one face.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Draw {
    /// Sex card `sex`.
    SexCard(u8),
    /// A pick's face.
    Face,
}

impl From<DollKind> for Draw {
    fn from(kind: DollKind) -> Self {
        match kind {
            DollKind::SexCard(sex) => Self::SexCard(sex),
            DollKind::Face(_) => Self::Face,
        }
    }
}

/// What selects a doll: the look and how it is drawn.
pub type DollKey = (u32, u8, u8, Draw);

pub fn key(d: &CreateDoll) -> DollKey {
    (
        d.look.appearance,
        d.look.chapter,
        d.look.dye,
        Draw::from(d.kind),
    )
}

/// The target size of a kind.
pub fn texels(draw: Draw) -> [u32; 2] {
    match draw {
        Draw::SexCard(_) => SEX_CARD_TEXELS,
        Draw::Face => CARD_TEXELS,
    }
}

/// The bytes of a finished doll's colour image (`OFFSCREEN_FORMAT`,
/// `R8G8B8A8`): what a kept doll holds, its scene dropped. Beside it, and
/// not counted: the target's depth attachment (at most 4 bytes a texel, the
/// device's format) and a Sex card's staged background, as large again.
fn image_bytes(draw: Draw) -> usize {
    let [w, h] = texels(draw).map(|t| usize::try_from(t).unwrap_or(usize::MAX));
    w.saturating_mul(h).saturating_mul(RGBA8_BYTES)
}

/// Scene index → its doll, for the requests whose size is the doll's.
/// `dolls` is positional: doll `i` is scene `i`'s, and a `None` (a look
/// that did not resolve) leaves scene `i` without one.
pub fn wanted(
    requests: &[GameSceneTexture],
    dolls: &[Option<CreateDoll>],
) -> Vec<(usize, UiTextureId, CreateDoll)> {
    requests
        .iter()
        .filter_map(|r| {
            let i = card_index(r.id)?.checked_sub(CREATE_SCENE_BASE)?;
            let doll = (*dolls.get(i)?)?;
            (r.size == texels(Draw::from(doll.kind))).then_some(())?;
            let texture = eden_mapdraw::epaint_adapter::texture_id(TextureId::User(r.tex.0));
            Some((i, texture, doll))
        })
        .collect()
}

/// One build for the workers.
pub struct Job {
    pub key: DollKey,
    pub card: CharacterCard,
    /// On show, not fetched ahead.
    pub urgent: bool,
}

/// Adds `job` behind the urgent ones, a prefetch behind everything.
pub fn push(queue: &mut VecDeque<Job>, job: Job) {
    let at = if job.urgent {
        queue.iter().take_while(|waiting| waiting.urgent).count()
    } else {
        queue.len()
    };
    queue.insert(at, job);
}

/// A doll a worker finished.
struct Done {
    key: DollKey,
    target: Result<BuiltTarget, RenderError>,
}

/// What a creation scene shows now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown {
    pub key: DollKey,
    pub texture: UiTextureId,
    pub finished: bool,
}

/// The doll cache's bookkeeping, apart from the GPU calls it decides: `T`
/// is what a finished doll holds (a [`BuiltTarget`]).
#[derive(Debug)]
pub struct DollBook<T> {
    /// Finished dolls no scene shows.
    pub kept: HashMap<DollKey, T>,
    /// [`Self::kept`]'s keys, oldest first.
    pub order: VecDeque<DollKey>,
    /// Scene index → what it shows.
    pub shown: BTreeMap<usize, Shown>,
    /// Sent to the workers and not back.
    pub queued: HashSet<DollKey>,
    /// Builds that failed: not asked again while creation is up.
    pub failed: HashSet<DollKey>,
    /// What the last sync asked for, in order, with its urgency.
    pub asked: Vec<(DollKey, bool)>,
}

impl<T> Default for DollBook<T> {
    fn default() -> Self {
        Self {
            kept: HashMap::new(),
            order: VecDeque::new(),
            shown: BTreeMap::new(),
            queued: HashSet::new(),
            failed: HashSet::new(),
            asked: Vec::new(),
        }
    }
}

impl<T> DollBook<T> {
    /// Whether every scene of `scenes` shows its finished doll.
    pub fn all_finished(&self, mut scenes: impl Iterator<Item = usize>) -> bool {
        scenes.all(|i| self.shown.get(&i).is_some_and(|s| s.finished))
    }

    /// This sync's asks, shown dolls first. Returns whether they differ
    /// from the last sync's: then what still waits is taken back
    /// ([`Self::taken_back`]), and a look still wanted is sent again.
    pub fn publish(&mut self, asks: Vec<(DollKey, bool)>) -> bool {
        let changed = asks != self.asked;
        self.asked = asks;
        changed
    }

    /// `waiting` will not be built. A job already in hand is not among them:
    /// it stays queued, so its look is not built twice.
    pub fn taken_back(&mut self, waiting: impl Iterator<Item = DollKey>) {
        for k in waiting {
            self.queued.remove(&k);
        }
    }

    /// Whether `k` must be sent: not kept, failed, queued, or already
    /// finished where it is wanted (`scene`, or any scene for a prefetch).
    /// One finished target shows in one scene, so a second scene showing the
    /// same look gets its own build.
    pub fn wants(&self, k: DollKey, scene: Option<usize>) -> bool {
        let finished = |s: &Shown| s.finished && s.key == k;
        let on_show = match scene {
            Some(i) => self.shown.get(&i).is_some_and(finished),
            None => self.shown.values().any(finished),
        };
        !(self.kept.contains_key(&k)
            || self.failed.contains(&k)
            || on_show
            || self.queued.contains(&k))
    }

    /// `k` went to the workers.
    pub fn sent(&mut self, k: DollKey) {
        self.queued.insert(k);
    }

    /// A worker answered `k`: built, or `None` (failed).
    pub fn finished(&mut self, k: DollKey, target: Option<T>) {
        self.queued.remove(&k);
        match target {
            Some(target) => self.keep(k, target),
            None => {
                self.failed.insert(k);
            }
        }
    }

    /// The workers went quiet: `ended` (they are gone) fails everything
    /// queued; a wait that timed out fails only the `waited` keys, the rest
    /// stay queued. Returns how many failed.
    pub fn silent(&mut self, ended: bool, waited: &[DollKey]) -> usize {
        let before = self.failed.len();
        if ended {
            self.failed.extend(self.queued.drain());
        } else {
            for k in waited {
                if self.queued.remove(k) {
                    self.failed.insert(*k);
                }
            }
        }
        self.failed.len().saturating_sub(before)
    }

    pub fn keep(&mut self, k: DollKey, target: T) {
        self.kept.insert(k, target);
        self.order.retain(|o| *o != k);
        self.order.push_back(k);
    }

    /// Takes `k`'s finished doll out of the cache.
    fn take(&mut self, k: DollKey) -> Option<T> {
        let target = self.kept.remove(&k)?;
        self.order.retain(|o| *o != k);
        Some(target)
    }

    /// Whether scene `i` already shows `k` under `texture` as well as it
    /// can (finished, or no finished doll is waiting for it).
    fn unchanged(&self, i: usize, texture: UiTextureId, k: DollKey) -> bool {
        self.shown.get(&i).is_some_and(|s| {
            s.key == k && s.texture == texture && (s.finished || !self.kept.contains_key(&k))
        })
    }

    /// Scene `i` no longer shows; `taken` is its target, which goes back
    /// to the cache if it was finished.
    fn hidden(&mut self, i: usize, taken: Option<T>) {
        if let (Some(s), Some(target)) = (self.shown.remove(&i), taken)
            && s.finished
        {
            self.keep(s.key, target);
        }
    }

    /// The image bytes the finished dolls hold, kept and shown (the
    /// instrument): what a doll holds once its scene is dropped,
    /// never the bytes its build wrote.
    pub fn image_bytes_held(&self) -> usize {
        let shown = self.shown.values().filter(|s| s.finished).map(|s| s.key);
        self.kept
            .keys()
            .copied()
            .chain(shown)
            .map(|k| image_bytes(k.3))
            .fold(0, usize::saturating_add)
    }

    /// Drops the oldest unshown dolls past [`CACHE_CAP`].
    fn trim(&mut self) {
        while self.kept.len() > CACHE_CAP {
            let Some(old) = self.order.pop_front() else {
                break;
            };
            self.kept.remove(&old);
        }
    }

    /// Creation is left: forgets everything (re-entering rebuilds) and
    /// returns the scenes that showed a doll.
    pub fn leave(&mut self) -> Vec<usize> {
        let scenes = self.shown.keys().copied().collect();
        *self = Self::default();
        scenes
    }
}

/// The creation dolls' targets, cached by look (see the module docs).
#[derive(Debug, Default)]
pub struct CreateDolls {
    pub archive: Option<PathBuf>,
    /// The Sex cards' backgrounds, male then female.
    backgrounds: [Option<Arc<UiImage>>; 2],
    workers: Option<workers::Workers<Job, Done>>,
    pub book: DollBook<BuiltTarget>,
}

impl CreateDolls {
    /// Dolls over the Sex backgrounds out of `res`, built out of
    /// `EDEN_GAME_DAT` (Eden's container first).
    pub fn with_art(res: &mut eden_ui::game::Resources) -> Self {
        Self {
            archive: eden_base::profile::game_dat(),
            backgrounds: SEX_BACKGROUND.map(|id| res.pixels(id)),
            ..Self::default()
        }
    }

    /// Gives every creation scene in `requests` its doll from `dolls` (by
    /// scene index, [`wanted`]): the finished target, or its stand-in until
    /// the workers deliver it. `prefetch` is built behind them. `card`
    /// dresses a look. `wait` (a still picture) blocks until every shown
    /// doll is finished.
    ///
    /// # Errors
    ///
    /// A GPU condition from a stand-in target.
    pub fn sync(
        &mut self,
        viewports: &mut UiViewports,
        requests: &[GameSceneTexture],
        dolls: &[Option<CreateDoll>],
        prefetch: &[CreateDoll],
        card: &dyn Fn(&CreateDoll) -> CharacterCard,
        wait: bool,
    ) -> Result<(), RenderError> {
        let wanted = wanted(requests, dolls);
        let asks = wanted
            .iter()
            .map(|(_, _, d)| (key(d), true))
            .chain(prefetch.iter().map(|d| (key(d), false)))
            .collect();
        if self.book.publish(asks)
            && let Some(workers) = self.workers.as_ref()
        {
            let waiting = workers.edit(std::mem::take);
            self.book.taken_back(waiting.iter().map(|job| job.key));
        }
        for &(i, _, d) in &wanted {
            self.ask(viewports, &d, Some(i), card);
        }
        for d in prefetch {
            self.ask(viewports, d, None, card);
        }
        self.receive(wait.then_some(&wanted[..]));
        // Scenes no longer shown give their doll back.
        let gone: Vec<usize> = self
            .book
            .shown
            .keys()
            .copied()
            .filter(|i| !wanted.iter().any(|w| w.0 == *i))
            .collect();
        for i in gone {
            self.hide(viewports, i);
        }
        // One finished target shows in one scene, so scenes sharing a look
        // get one build each, one per round: a still (`wait`) runs the
        // rounds here, a live frame takes one round a frame.
        let rounds = if wait { wanted.len().max(1) } else { 1 };
        for round in 0..rounds {
            if round > 0 {
                if self.book.all_finished(wanted.iter().map(|w| w.0)) {
                    break;
                }
                for &(i, _, d) in &wanted {
                    self.ask(viewports, &d, Some(i), card);
                }
                self.receive(Some(&wanted[..]));
            }
            for &(i, texture, doll) in &wanted {
                self.show(viewports, i, texture, &doll)?;
            }
        }
        self.book.trim();
        Ok(())
    }

    /// Creation is left: every doll is dropped, its scene's target with it,
    /// and the workers stop (after the step in hand) with their open
    /// archive. The next [`Self::sync`] starts again from nothing.
    pub fn leave(&mut self, viewports: &mut UiViewports) {
        self.workers = None;
        for i in self.book.leave() {
            if let Some(id) = scene_id(i) {
                viewports.remove_target(id);
            }
        }
    }

    /// The renderer was lost, and every target with it: the dolls and the
    /// workers, which build on its device, are dropped. The next
    /// [`Self::sync`] starts again from nothing on the new renderer.
    pub fn new_renderer(&mut self) {
        self.workers = None;
        self.book = DollBook::default();
    }

    /// Queues `d` for `scene` (`None`: a prefetch) unless the book has it.
    fn ask(
        &mut self,
        viewports: &UiViewports,
        d: &CreateDoll,
        scene: Option<usize>,
        card: &dyn Fn(&CreateDoll) -> CharacterCard,
    ) {
        let k = key(d);
        if !self.book.wants(k, scene) {
            return;
        }
        if self.workers.is_none() {
            let work = Work {
                builder: viewports.target_builder(),
                backgrounds: self.backgrounds.clone(),
            };
            self.workers = workers::Workers::start(
                "create-dolls",
                workers::count(),
                workers::open(self.archive.clone()),
                move |loader, job, stop| work.run(loader, &job, stop),
            );
        }
        let Some(workers) = self.workers.as_ref() else {
            return;
        };
        let job = Job {
            key: k,
            card: card(d),
            urgent: scene.is_some(),
        };
        workers.edit(|queue| push(queue, job));
        self.book.sent(k);
    }

    /// Takes what the workers finished. With `wait`, blocks until every
    /// shown doll in it has been answered.
    fn receive(&mut self, wait: Option<&[(usize, UiTextureId, CreateDoll)]>) {
        loop {
            let Some(workers) = self.workers.as_ref() else {
                return;
            };
            let waited: Vec<DollKey> = wait
                .unwrap_or_default()
                .iter()
                .map(|(_, _, d)| key(d))
                .filter(|k| self.book.queued.contains(k))
                .collect();
            let next = workers.answer((!waited.is_empty()).then_some(WAIT_PER_DOLL));
            let done = match next {
                Ok(done) => done,
                Err(ended) => {
                    let failed = self.book.silent(ended, &waited);
                    if failed > 0 {
                        tracing::warn!(
                            dolls = failed,
                            ended,
                            "ui create dolls: the workers ended or a wait timed out; those dolls show their stand-ins"
                        );
                    }
                    return;
                }
            };
            let target = done
                .target
                .inspect_err(|error| {
                    tracing::warn!(%error, "ui create dolls: a doll did not build; it shows its stand-in");
                })
                .ok();
            self.book.finished(done.key, target);
            tracing::debug!(
                kept = self.book.kept.len(),
                image_bytes_held = self.book.image_bytes_held(),
                "ui create dolls: a doll arrived"
            );
        }
    }

    /// Scene `i` no longer shows: a finished doll goes back to the cache.
    fn hide(&mut self, viewports: &mut UiViewports, i: usize) {
        let taken = scene_id(i).and_then(|id| viewports.take_target(id));
        self.book.hidden(i, taken);
    }

    /// Scene `i` shows `d` under `texture`: finished if built, else its
    /// stand-in.
    fn show(
        &mut self,
        viewports: &mut UiViewports,
        i: usize,
        texture: UiTextureId,
        d: &CreateDoll,
    ) -> Result<(), RenderError> {
        let k = key(d);
        if self.book.unchanged(i, texture, k) {
            return Ok(());
        }
        if self.book.shown.contains_key(&i) {
            self.hide(viewports, i);
        }
        let Some(id) = scene_id(i) else {
            return Ok(());
        };
        let (target, finished) = if let Some(target) = self.book.take(k) {
            (target, true)
        } else {
            let size = texels(k.3);
            let stand_in = viewports
                .target_builder()
                .background(size, stand_in(&self.backgrounds, k.3, size))?;
            (stand_in, false)
        };
        viewports.show_target(id, texture, target);
        self.book.shown.insert(
            i,
            Shown {
                key: k,
                texture,
                finished,
            },
        );
        Ok(())
    }

    /// Whether every scene in `scenes` shows its finished doll.
    #[cfg(any(test, feature = "test-support"))]
    pub fn shows_finished(&self, scenes: &[usize]) -> bool {
        scenes
            .iter()
            .all(|i| self.book.shown.get(i).is_some_and(|s| s.finished))
    }

    /// Whether nothing is held: no workers, no doll, nothing asked.
    #[cfg(any(test, feature = "test-support"))]
    pub fn holds_nothing(&self) -> bool {
        self.workers.is_none()
            && self.book.kept.is_empty()
            && self.book.shown.is_empty()
            && self.book.queued.is_empty()
            && self.book.failed.is_empty()
            && self.book.asked.is_empty()
    }
}

/// Creation scene `i`'s viewport id.
fn scene_id(i: usize) -> Option<u32> {
    card_scene(CREATE_SCENE_BASE.checked_add(i)?).map(|v| v.0)
}

/// What a doll shows under (and until) it: a Sex card's background, or
/// nothing under a face.
fn stand_in(
    backgrounds: &[Option<Arc<UiImage>>; 2],
    draw: Draw,
    size: [u32; 2],
) -> TargetBackground<'_> {
    match draw {
        Draw::SexCard(sex) => backgrounds
            .get(usize::from(sex))
            .and_then(Option::as_deref)
            .and_then(|image| fit_texels(image, size))
            .map_or(
                TargetBackground::Colour(SEX_FALLBACK_COLOUR),
                TargetBackground::Image,
            ),
        Draw::Face => TargetBackground::Colour(FACE_CLEAR),
    }
}

/// What the workers share.
struct Work {
    builder: TargetBuilder,
    backgrounds: [Option<Arc<UiImage>>; 2],
}

impl Work {
    /// `job`'s doll; `None` when told to stop. Rendered once, a doll is a
    /// still picture: it keeps its image and frees its scene's pages.
    fn run(&self, loader: Option<&PregameLoader>, job: &Job, stop: &AtomicBool) -> Option<Done> {
        // As the world loads a player, so its parts draw with the world
        // agent pass's per-part states.
        let model = loader.and_then(|l| card_model(l, &job.card));
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let target = self.build(model.as_ref(), job.key.3).map(|mut target| {
            target.drop_scene();
            target
        });
        Some(Done {
            key: job.key,
            target,
        })
    }

    fn build(&self, model: Option<&AgentModel>, draw: Draw) -> Result<BuiltTarget, RenderError> {
        let size = texels(draw);
        let (fov, sex) = match draw {
            Draw::SexCard(_) => (sex_fov_y(), true),
            Draw::Face => (card_camera(None).1, false),
        };
        self.builder.scene(
            size,
            stand_in(&self.backgrounds, draw, size),
            SceneCamera {
                up: GAME_UP,
                axis: [0.0, 1.0, 0.0],
                fov_y_radians: fov,
            },
            // Assumed: the doll's two lights stand in for the character light zone.
            DollCamera::default().rig(),
            |scene| {
                match model {
                    Some(model) => crate::doll_draw::load_doll_model(scene, model, 1.0)?,
                    None => load_character(scene, None, "a creation doll")?,
                }
                scene.frame_on(Some(Subject::Character));
                let point = |id| model.and_then(|m| m.rest_point(id));
                let (pose, fov) = if sex {
                    sex_card_camera(point(SEX_POINT))
                } else {
                    card_camera(point(CARD_POINT))
                };
                scene.set_pose(Some(pose));
                scene.set_fov_y_radians(fov);
                Ok(())
            },
        )
    }
}

/// Card `card`'s character as the world loads a player
/// (`PregameLoader::agent_model`: its appearance word and worn pieces);
/// `None` (logged, never by name) when it will not load.
fn card_model(loader: &PregameLoader, card: &CharacterCard) -> Option<AgentModel> {
    let (appearance, worn) = eden_client::geometry::appearance_of(Some(card));
    let key = ModelKey::from(AgentKind::Player { appearance, worn });
    match loader.agent_model(&key) {
        Ok(model) => Some(model),
        Err(error) => {
            tracing::warn!(
                %error,
                "ui create dolls: the model did not load (appearance {appearance:#010x})"
            );
            None
        }
    }
}
