//! The roster's cards: which are held, loaded and drawn.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use eden_client::ui_art::UiImage;
#[cfg(test)]
use eden_client::ui_missions::MissionNames;
use eden_client::{CharacterCard, CharacterGeometry, CharacterName, PregameLoader};
use eden_render::ui_viewport::{BuiltTarget, TargetBackground, TargetBuilder, UiViewports};
use eden_render::{RenderError, Scene, SceneCamera, Subject, UiTextureId};
use eden_ui::game::viewport::{CARD_TEXELS, card_index, card_scene};
use eden_ui::game::{GameSceneTexture, ViewportId};
use egui::epaint::TextureId;

#[cfg(test)]
use super::card_art::CARD_BACKGROUND_DEFAULT;
use super::card_art::{
    CARD_FALLBACK_COLOUR, CARD_HALF_FOV, CARD_PLACEHOLDER_FACE, CARD_POINT, CardArt,
    card_background_files, card_camera, card_light, card_outpost, fit_texels,
};
use super::decode::{decode_card, load_character};
use super::{GAME_UP, RosterCard, workers};

/// Where a card the ring shows has its picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Held {
    /// A stand-in, sampled as this texture: the placeholder face while the
    /// character is still building, or the
    /// flat colour where it never will (an index past the roster, a size
    /// that is not [`CARD_TEXELS`]).
    Art(UiTextureId),
    /// The finished card, sampled as this texture.
    Finished(UiTextureId),
}

/// One change [`plan`] asks of the viewports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    /// Show the card's finished target under this texture: out of the kept
    /// set, or re-pointed from the texture it had.
    Show(usize, UiTextureId),
    /// Show the stand-in under this texture.
    Art(usize, UiTextureId),
    /// The ring no longer shows the card: a finished card is kept, texels
    /// and all, for its next visit; a stand-in is dropped.
    Hide(usize),
}

/// One card the ring asks for: roster index, texture, and whether it can
/// ever be finished (in the roster, at [`CARD_TEXELS`]).
type Wanted = (usize, UiTextureId, bool);

/// What `wanted` asks of `held` (the cards in view) and `kept` (finished
/// cards out of view, or just built). A finished card is never built twice:
/// a revisit shows it from `kept`.
pub(super) fn plan(
    wanted: &[Wanted],
    held: &BTreeMap<usize, Held>,
    kept: &BTreeSet<usize>,
) -> Vec<Step> {
    let mut steps = Vec::new();
    for &(card, texture, buildable) in wanted {
        match held.get(&card) {
            Some(&Held::Finished(t)) if t == texture => {}
            Some(Held::Finished(_)) => steps.push(Step::Show(card, texture)),
            _ if buildable && kept.contains(&card) => steps.push(Step::Show(card, texture)),
            Some(&Held::Art(t)) if t == texture => {}
            _ => steps.push(Step::Art(card, texture)),
        }
    }
    for &card in held.keys() {
        if !wanted.iter().any(|&(c, _, _)| c == card) {
            steps.push(Step::Hide(card));
        }
    }
    steps
}

/// A card the preload finished: its roster index, its target, and the
/// character it decoded (`None`: it shows the placeholder prism).
struct Built {
    card: usize,
    pub(super) target: Result<BuiltTarget, RenderError>,
    character: Option<Arc<CharacterGeometry>>,
    pub(super) idle: Option<CardIdle>,
    /// Its animated texture stages.
    uv: eden_mapdraw::uv_scroll::UvScroll,
}

/// A card character's idle (the client animates EVERY slot model each frame, the
/// cards' too) and the card scene's parts it poses.
pub(super) struct CardIdle {
    clip: eden_client::agent_model::pregame_idle::PregameIdle,
    pub(super) ids: Vec<Option<eden_render::PartId>>,
    pub(super) siblings: Option<crate::doll_draw::siblings::Siblings>,
    /// The rest pose's point [`CARD_POINT`], where the clip has none.
    pub(super) rest: Option<[f32; 3]>,
    /// Seconds the clip has run (a shot holds it at `EDEN_ANIM_T`).
    pub(super) elapsed: f32,
    /// Whether the shown target carries the clip's current pose.
    posed: bool,
}

/// Loads a card's character (or the placeholder) as the stage loads its
/// own: under the chapter's mod2x, lit by its character zone
/// ([`card_light`]). Returns each geometry part's scene part.
///
/// # Errors
///
/// A GPU condition from an upload.
fn load_card_character(
    scene: &mut Scene,
    geometry: Option<&CharacterGeometry>,
    (chapter, mod2x): (Option<u32>, bool),
) -> Result<
    (
        Vec<Option<eden_render::PartId>>,
        eden_mapdraw::uv_scroll::UvScroll,
    ),
    RenderError,
> {
    let Some(geometry) = geometry else {
        load_character(scene, None, "a character-select card")?;
        return Ok((Vec::new(), eden_mapdraw::uv_scroll::UvScroll::default()));
    };
    let (atlases, uploaded) = crate::pregame_scene::upload_character_textures(scene, geometry)?;
    let (_, _, ids, uv) = crate::pregame_scene::load_character_parts_with_uv(
        scene,
        geometry,
        (&atlases, &uploaded),
        ([0.0; 3], 1.0),
        mod2x,
    )?;
    if let Some(chapter) = chapter {
        crate::pregame_scene::light_by_character_zone(scene, (Some(geometry), &ids), chapter);
    }
    Ok((ids, uv))
}

/// The workers that decode and build every roster card once, the standing card
/// and the ring's first.
#[derive(Debug)]
struct Preload {
    pub(super) workers: workers::Workers<usize, Built>,
    /// The cards not answered yet.
    pub(super) pending: BTreeSet<usize>,
}

/// A card the preload finished: its decoded character and its idle (`None`:
/// it stands still).
pub type Preloaded = (
    Arc<CharacterGeometry>,
    Option<eden_client::agent_model::pregame_idle::PregameIdle>,
);

/// What the preload has of a card.
#[derive(Debug)]
pub enum Loading<T> {
    /// It was built.
    Ready(T),
    /// It will be answered.
    Coming,
    /// Nothing, and nothing is coming: not in the roster, or it did not
    /// decode.
    Nothing,
}

/// Moves `card` to the front of `queue`, if it still waits there.
pub(super) fn to_front(queue: &mut std::collections::VecDeque<usize>, card: usize) {
    if let Some(at) = queue.iter().position(|&c| c == card) {
        queue.remove(at);
        queue.push_front(card);
    }
}

/// How long a waiting [`CardThumbnails::sync`] waits for one card.
pub(super) const WAIT_PER_CARD: Duration = Duration::from_secs(30);

/// The character-select card thumbnails.
///
/// The client builds every roster card's character when the screen's cards
/// are created and streams its textures in over later frames;
/// until then a card shows the silhouette
/// face. So here the first card the ring asks for, or the card to stand, starts
/// the workers that decode and build **every** roster card (those first), and a
/// card shows that face until its target arrives. A finished card leaving the ring is kept, texels and
/// scene, and shown again without work when it comes back. Nothing decodes,
/// uploads or builds a pipeline on the frame (a new card cost 80–600 ms
/// there, measured).
#[derive(Debug, Default)]
pub struct CardThumbnails {
    /// The card art per character ([`card_background_file`]), or a flat
    /// colour without it.
    background: CardArt,
    /// The face a card shows until its target arrives
    /// ([`CARD_PLACEHOLDER_FACE`]).
    placeholder: Option<Arc<UiImage>>,
    /// The archive the preload opens (`EDEN_GAME_DAT`); without one, every
    /// card is the placeholder prism.
    pub(super) archive: Option<PathBuf>,
    /// What each roster card draws (its [`card_outpost`] picks its art), to
    /// notice a new roster.
    roster: Vec<RosterCard>,
    /// The cards the ring shows.
    pub(super) held: BTreeMap<usize, Held>,
    /// Finished cards the ring does not show.
    pub(super) kept: BTreeMap<usize, BuiltTarget>,
    /// The pregame chapter whose character zone lights the cards
    /// ([`card_light`]); `None` off the pregame.
    chapter: Option<u32>,
    /// Every finished card's idle, by roster index.
    pub(super) idles: BTreeMap<usize, CardIdle>,
    /// Every finished card's animated texture stages, by roster index.
    uvs: BTreeMap<usize, eden_mapdraw::uv_scroll::UvScroll>,
    /// Every decoded character, by roster index.
    characters: BTreeMap<usize, Arc<CharacterGeometry>>,
    /// The card to stand in the scene: it is built first, a waiting
    /// [`Self::sync`] waits for it too.
    standing: Option<usize>,
    preload: Option<Preload>,
    /// The preload was started for this roster (it may have finished).
    started: bool,
    /// Targets the preload delivered for this roster.
    pub(super) arrived: usize,
    /// The first card scene this set answers (`card_scene(base + i)` is card
    /// `i`): 0, the ring's roster (the creation dolls, from
    /// `CREATE_SCENE_BASE`, are `ui_pregame::create_dolls`').
    base: usize,
}

/// `card` without its name: what selects its geometry, for the preload.
pub(super) fn geometry_only(card: &CharacterCard) -> CharacterCard {
    CharacterCard {
        name: CharacterName::new(String::new()),
        error: card.error,
        last_outpost: card.last_outpost,
        campaign: card.campaign,
        level: card.level,
        is_pvp: card.is_pvp,
        helm_shown: card.helm_shown,
        has_guild: card.has_guild,
        primary_profession: card.primary_profession,
        secondary_profession: card.secondary_profession,
        appearance_word: card.appearance_word,
        worn: card.worn.clone(),
        dye: card.dye.clone(),
        beta_modes: card.beta_modes,
    }
}

/// What the preload's workers share.
struct PreloadWork {
    pub(super) cards: Vec<CharacterCard>,
    builder: TargetBuilder,
    background: CardArt,
    /// The pregame chapter whose character zone lights the cards.
    chapter: Option<u32>,
}

/// Reports what card `card` cost (decode, upload, pipelines and render, the
/// wait for its idle) and what it had to build from: `geometry`, whether its
/// target was `built` and whether it `idles`.
fn report_card(
    card: usize,
    spent: [Duration; 4],
    geometry: Option<&CharacterGeometry>,
    (built, idles): (bool, bool),
) {
    let [decode, upload, render, idle] = spent.map(|t| t.as_secs_f64() * 1000.0);
    eden_base::report(&format_args!(
        "card preload: card {card}: decode {decode:.1} ms, upload {upload:.1}, pipelines and render {render:.1}, idle {idle:.1} more"
    ));
    // One line per card (a card can draw blank while the
    // warn! lines are filtered out): what it had to build from.
    eden_base::report(&format_args!(
        "card preload: card {card}: geometry {}, point 0x9a20 {}, parts {} ({} skipped),                  atlases {}, target {}",
        if geometry.is_some() {
            "decoded"
        } else {
            "none"
        },
        if geometry.and_then(|g| g.action_point(CARD_POINT)).is_some() {
            "found"
        } else {
            "missing (fallback target)"
        },
        geometry.map_or(0, eden_client::CharacterGeometry::len),
        geometry.map_or(0, eden_client::CharacterGeometry::skipped),
        geometry.map_or(0, |g| g.atlases().len()),
        if built { "built" } else { "failed" },
    ));
    if geometry.is_some() && !idles {
        eden_base::report(&format_args!(
            "card preload: card {card}: no idle (it stands still)"
        ));
    }
}

impl CardIdle {
    /// `clip` over the scene parts `ids`, or `None` when its parts are not
    /// the drawn geometry's (it stands still).
    pub(super) fn new(
        clip: eden_client::agent_model::pregame_idle::PregameIdle,
        ids: Vec<Option<eden_render::PartId>>,
        rest: Option<[f32; 3]>,
    ) -> Option<Self> {
        if clip.drawn_len() != ids.len() {
            // The stage's "idle's parts are not the drawn character's" case.
            eden_base::report(&format_args!(
                "card preload: the idle's model has {} parts, the card {}",
                clip.drawn_len(),
                ids.len()
            ));
        }
        (clip.drawn_len() == ids.len()).then(|| Self {
            siblings: crate::doll_draw::siblings::Siblings::of(clip.model()),
            clip,
            ids,
            rest,
            elapsed: 0.0,
            posed: false,
        })
    }
}

impl CardThumbnails {
    /// Cards over the client's card art out of `res` (a flat colour when it
    /// has none), built out of `EDEN_GAME_DAT`. Each card takes the art of its
    /// character's last outpost's region: see `card_background_file`.
    pub fn with_art(res: &mut eden_ui::game::Resources) -> Self {
        let archive = eden_base::profile::game_dat();
        let images = card_background_files()
            .into_iter()
            .filter_map(|file| Some((file, res.pixels(file)?)))
            .collect();
        Self {
            placeholder: res.pixels(CARD_PLACEHOLDER_FACE),
            background: CardArt {
                images,
                missions: eden_base::game_tables::exe_tables().0,
            },
            archive,
            ..Self::default()
        }
    }

    /// `card`'s scene id in this set.
    fn scene_of(&self, card: usize) -> Option<ViewportId> {
        card_scene(card.checked_add(self.base)?)
    }

    /// Every card over `background` (`None`: a flat colour), out of
    /// `archive`.
    #[cfg(test)]
    pub(super) fn with_background(
        background: Option<Arc<UiImage>>,
        archive: Option<PathBuf>,
    ) -> Self {
        Self {
            background: CardArt {
                images: background
                    .map(|i| (CARD_BACKGROUND_DEFAULT, i))
                    .into_iter()
                    .collect(),
                missions: MissionNames::empty(),
            },
            archive,
            ..Self::default()
        }
    }

    /// The card to stand ([`Self::preloaded`]) from the next [`Self::sync`]
    /// on; one that still waits to be built is the next one built.
    pub fn set_standing(&mut self, card: Option<usize>) {
        if self.standing == card {
            return;
        }
        self.standing = card;
        if let (Some(card), Some(preload)) = (card, &self.preload) {
            preload.workers.edit(|queue| to_front(queue, card));
        }
    }

    /// Roster card `card`'s decoded character and its idle from its start
    /// (`None`: it stands still), for the backdrop to stand: the frame
    /// decodes neither.
    pub fn preloaded(&self, card: usize) -> Loading<Preloaded> {
        if let Some(character) = self.characters.get(&card) {
            let idle = self.idles.get(&card).map(|idle| idle.clip.twin());
            return Loading::Ready((Arc::clone(character), idle));
        }
        let pending = |p: &Preload| p.pending.contains(&card);
        if self.preload.as_ref().is_some_and(pending) {
            Loading::Coming
        } else {
            Loading::Nothing
        }
    }

    /// Whether the preload has answered for every card in `requests` (built,
    /// or failed for good); not before it started.
    pub fn answered(&self, requests: &[GameSceneTexture]) -> bool {
        self.started
            && self.preload.as_ref().is_none_or(|p| {
                requests
                    .iter()
                    .filter_map(|r| card_index(r.id)?.checked_sub(self.base))
                    .all(|card| !p.pending.contains(&card))
            })
    }

    /// Whether the preload has answered for every roster card.
    #[cfg(any(test, feature = "test-support"))]
    pub fn settled(&self) -> bool {
        self.started && self.preload.is_none()
    }

    /// Gives every card scene in `requests` a target: its finished card, or
    /// the placeholder face until the preload delivers it. Ignores every other scene id.
    /// The first card asked for or to stand starts the preload for `roster`;
    /// a new roster drops everything and starts again. `wait` (a still
    /// picture) blocks until every requested card and the standing one is
    /// finished or has failed. A card that will not decode shows the
    /// placeholder prism; an index past the roster shows the background alone.
    ///
    /// # Errors
    ///
    /// A GPU condition from an art target.
    pub fn sync(
        &mut self,
        viewports: &mut UiViewports,
        requests: &[GameSceneTexture],
        roster: &[CharacterCard],
        wait: bool,
    ) -> Result<(), RenderError> {
        let key: Vec<_> = roster
            .iter()
            .map(|c| {
                (
                    c.appearance_word,
                    card_outpost(c),
                    c.worn.clone(),
                    c.dye.clone(),
                )
            })
            .collect();
        if key != self.roster {
            self.reset(viewports);
            self.roster = key;
        }
        let wanted: Vec<Wanted> = requests
            .iter()
            .filter_map(|r| {
                let card = card_index(r.id)?.checked_sub(self.base)?;
                let texture = eden_mapdraw::epaint_adapter::texture_id(TextureId::User(r.tex.0));
                Some((card, texture, card < roster.len() && r.size == CARD_TEXELS))
            })
            .collect();
        let buildable = wanted.iter().filter(|w| w.2).map(|w| w.0);
        let standing = self.standing.filter(|&card| card < roster.len());
        let first: Vec<usize> = standing.into_iter().chain(buildable).collect();
        if !self.started && !first.is_empty() {
            self.start(viewports, &first, roster);
        }
        self.receive(wait.then_some(&first[..]));
        let kept: BTreeSet<usize> = self.kept.keys().copied().collect();
        for step in plan(&wanted, &self.held, &kept) {
            self.apply(viewports, step, requests)?;
        }
        Ok(())
    }

    /// Starts the preload: the cards of `first` first, then the rest in
    /// roster order.
    pub(super) fn start(
        &mut self,
        viewports: &UiViewports,
        first: &[usize],
        roster: &[CharacterCard],
    ) {
        self.started = true;
        let mut pending = BTreeSet::new();
        let order: Vec<usize> = first
            .iter()
            .copied()
            .chain(0..roster.len())
            .filter(|&card| pending.insert(card))
            .collect();
        let work = PreloadWork {
            // The workers need what selects the geometry, never the name.
            cards: roster.iter().map(geometry_only).collect(),
            builder: viewports.target_builder(),
            background: self.background.clone(),
            chapter: self.chapter,
        };
        self.preload = workers::Workers::start(
            "card-preload",
            workers::count().min(order.len()),
            workers::open(self.archive.clone()),
            move |loader, card, stop| work.build(loader, card, stop),
        )
        .map(|workers| {
            workers.edit(|queue| queue.extend(order));
            Preload { workers, pending }
        });
    }

    /// Takes what the preload finished; the workers end with the last card.
    /// With `wait`, blocks until every card in it has been answered (or the
    /// preload has ended).
    pub(super) fn receive(&mut self, wait: Option<&[usize]>) {
        let Some(mut preload) = self.preload.take() else {
            return;
        };
        while !preload.pending.is_empty() {
            let waiting =
                wait.is_some_and(|cards| cards.iter().any(|card| preload.pending.contains(card)));
            let built = match preload.workers.answer(waiting.then_some(WAIT_PER_CARD)) {
                Ok(built) => built,
                Err(ended) => {
                    if ended || waiting {
                        // Nothing more is coming: what never arrived keeps the placeholder face.
                        tracing::warn!(
                            cards = preload.pending.len(),
                            "ui viewport: the card preload ended early; those cards show the placeholder face"
                        );
                    } else {
                        self.preload = Some(preload);
                    }
                    return;
                }
            };
            preload.pending.remove(&built.card);
            match built.target {
                Ok(target) => {
                    self.arrived = self.arrived.saturating_add(1);
                    self.kept.insert(built.card, target);
                }
                Err(error) => {
                    tracing::warn!(card = built.card, %error, "ui viewport: the card did not build; it shows the placeholder face");
                }
            }
            if let Some(character) = built.character {
                self.characters.insert(built.card, character);
            }
            if let Some(idle) = built.idle {
                self.idles.insert(built.card, idle);
            }
            if !built.uv.is_empty() {
                self.uvs.insert(built.card, built.uv);
            }
        }
    }

    /// Carries out one [`plan`] step.
    pub(super) fn apply(
        &mut self,
        viewports: &mut UiViewports,
        step: Step,
        requests: &[GameSceneTexture],
    ) -> Result<(), RenderError> {
        let base = self.base;
        let scene_id = |card: usize| card_scene(card.checked_add(base)?).map(|v| v.0);
        match step {
            Step::Hide(card) => {
                let taken = scene_id(card).and_then(|id| viewports.take_target(id));
                if let (Some(Held::Finished(_)), Some(target)) = (self.held.remove(&card), taken) {
                    self.kept.insert(card, target);
                }
            }
            Step::Show(card, texture) => {
                let Some(id) = scene_id(card) else {
                    return Ok(());
                };
                let target = match self.kept.remove(&card) {
                    Some(target) => Some(target),
                    None => viewports.take_target(id),
                };
                if let Some(target) = target {
                    viewports.show_target(id, texture, target);
                    self.held.insert(card, Held::Finished(texture));
                }
            }
            Step::Art(card, texture) => {
                let Some(id) = scene_id(card) else {
                    return Ok(());
                };
                let size = requests
                    .iter()
                    .find(|r| r.id.0 == id)
                    .map_or(CARD_TEXELS, |r| r.size);
                let art = self.art(size, self.roster.get(card).map(|r| r.1));
                let target = viewports.target_builder().background(size, art)?;
                viewports.show_target(id, texture, target);
                self.held.insert(card, Held::Art(texture));
            }
        }
        Ok(())
    }

    /// What a card of `size` shows until its target arrives: the client's
    /// placeholder face, else the art of `outpost` (the card's
    /// [`card_outpost`]), when it fits and the card is in the roster
    /// (`outpost` is `Some`); else the flat colour.
    #[allow(clippy::option_option, reason = "no outpost asked / none / one")]
    pub(super) fn art(&self, size: [u32; 2], outpost: Option<Option<u16>>) -> TargetBackground<'_> {
        self.placeholder
            .as_deref()
            .or_else(|| self.background.image(outpost.flatten()))
            .filter(|_| outpost.is_some())
            .and_then(|image| fit_texels(image, size))
            .map_or(
                TargetBackground::Colour(CARD_FALLBACK_COLOUR),
                TargetBackground::Image,
            )
    }

    /// Drops every target and the preload: a new roster.
    fn reset(&mut self, viewports: &mut UiViewports) {
        for &card in self.held.keys() {
            if let Some(id) = self.scene_of(card) {
                viewports.take_target(id.0);
            }
        }
        self.new_renderer();
    }

    /// The renderer was lost, and every shown target with it: the finished
    /// cards and the preload, which builds on its device, are dropped. The
    /// next [`Self::sync`] builds the roster again on the new renderer.
    pub fn new_renderer(&mut self) {
        *self = Self {
            placeholder: self.placeholder.take(),
            background: std::mem::take(&mut self.background),
            archive: self.archive.take(),
            chapter: self.chapter,
            base: self.base,
            standing: self.standing,
            ..Self::default()
        };
    }

    /// Lights the cards by `chapter`'s character zone ([`card_light`]); a
    /// change rebuilds every card.
    pub fn set_chapter(&mut self, viewports: &mut UiViewports, chapter: Option<u32>) {
        if chapter != self.chapter {
            self.chapter = chapter;
            self.reset(viewports);
        }
    }

    /// One frame: every slot model's idle moves on `dt`, and every drawn card
    /// is re-rendered, its camera on the animated model's point [`CARD_POINT`].
    /// `hold` (a shot's `EDEN_ANIM_T`) holds every clip at that time. The cloth
    /// steps in `wind` (the chapter's global wind force), and each shown card's
    /// animated texture stages step as a world agent's.
    pub fn animate(
        &mut self,
        viewports: &mut UiViewports,
        (dt, hold): (f32, Option<f32>),
        wind: [f32; 3],
    ) {
        let base = self.base;
        for (&card, uv) in &mut self.uvs {
            let shown = matches!(self.held.get(&card), Some(Held::Finished(_)));
            if let Some(scene) = card
                .checked_add(base)
                .and_then(card_scene)
                .filter(|_| shown)
                .and_then(|id| viewports.target_scene(id.0))
            {
                uv.advance(scene, (dt, hold), |_, _| true, |_| None);
            }
        }
        for (&card, idle) in &mut self.idles {
            let step = hold.map_or(dt, |t| (t - idle.elapsed).max(0.0));
            if step > 0.0 {
                idle.clip.advance_in_wind(step, wind);
                idle.elapsed += step;
                idle.posed = false;
            }
            let shown = matches!(self.held.get(&card), Some(Held::Finished(_)));
            if idle.posed || !shown {
                continue;
            }
            let Some(id) = card.checked_add(base).and_then(card_scene) else {
                continue;
            };
            let (Some(palettes), Some(scene)) =
                (idle.clip.drawn_palettes(), viewports.target_scene(id.0))
            else {
                continue;
            };
            let _ = crate::pregame_scene::pose_character(
                scene,
                (&idle.ids, idle.siblings.as_ref()),
                &palettes,
                [0.0; 3],
                1.0,
            );
            let (pose, _) = card_camera(idle.clip.point(CARD_POINT).or(idle.rest));
            scene.set_pose(Some(pose));
            idle.posed = true;
        }
    }
}

impl PreloadWork {
    /// Card `card` decoded and built, its idle loaded beside it (as long a
    /// load as the character's own); `None` when told to stop.
    pub(super) fn build(
        &self,
        loader: Option<&PregameLoader>,
        card: usize,
        stop: &AtomicBool,
    ) -> Option<Built> {
        std::thread::scope(|scope| {
            // Seed 0, as the stage character's (`ui_pregame::backdrop::StandingIdle`).
            let clip = || loader.and_then(|loader| loader.character_idle(self.cards.get(card), 0));
            let beside = std::thread::Builder::new()
                .name("card-idle".to_owned())
                .spawn_scoped(scope, clip);
            self.build_with(loader, card, stop, || match beside {
                Ok(thread) => thread.join().unwrap_or_default(),
                Err(_) => clip(),
            })
        })
    }

    /// [`Self::build`] with `clip`, which waits for the card's idle.
    fn build_with(
        &self,
        loader: Option<&PregameLoader>,
        card: usize,
        stop: &AtomicBool,
        clip: impl FnOnce() -> Option<eden_client::agent_model::pregame_idle::PregameIdle>,
    ) -> Option<Built> {
        let began = std::time::Instant::now();
        let geometry = loader.and_then(|loader| decode_card(loader, card, self.cards.get(card)));
        let decoded = began.elapsed();
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let mut uploaded = decoded;
        let outpost = self.cards.get(card).and_then(card_outpost);
        let art = self
            .background
            .image(outpost)
            .and_then(|image| fit_texels(image, CARD_TEXELS))
            .map_or(
                TargetBackground::Colour(CARD_FALLBACK_COLOUR),
                TargetBackground::Image,
            );
        let (rig, mod2x) = card_light(self.chapter);
        let point = geometry.as_ref().and_then(|g| g.action_point(CARD_POINT));
        let (mut ids, mut uv) = (Vec::new(), eden_mapdraw::uv_scroll::UvScroll::default());
        let target = self.builder.scene(
            CARD_TEXELS,
            art,
            SceneCamera {
                up: GAME_UP,
                axis: [0.0, 1.0, 0.0],
                fov_y_radians: 2.0 * CARD_HALF_FOV,
            },
            rig,
            |scene| {
                (ids, uv) = load_card_character(scene, geometry.as_ref(), (self.chapter, mod2x))?;
                scene.frame_on(Some(Subject::Character));
                let (pose, fov) = card_camera(point);
                scene.set_pose(Some(pose));
                scene.set_fov_y_radians(fov);
                uploaded = began.elapsed();
                Ok(())
            },
        );
        let rendered = began.elapsed();
        // How many of the decoded parts the scene
        // took (a part it refuses leaves a hole), and what selects the
        // geometry, so a card can be rebuilt offline. No name.
        let drawn = (ids.iter().flatten().count(), ids.len());
        if let Some(held) = self.cards.get(card) {
            eden_base::report(&format_args!(
                "card preload: card {card}: appearance {:#010x}, helm shown {}, worn {:?}, dye {:?}; {} of {} parts in the scene",
                held.appearance_word, held.helm_shown, held.worn, held.dye, drawn.0, drawn.1
            ));
        }
        let idle = clip()
            .filter(|_| geometry.is_some())
            .and_then(|clip| CardIdle::new(clip, ids, point));
        let spent = [
            decoded,
            uploaded.saturating_sub(decoded),
            rendered.saturating_sub(uploaded),
            began.elapsed().saturating_sub(rendered),
        ];
        report_card(
            card,
            spent,
            geometry.as_ref(),
            (target.is_ok(), idle.is_some()),
        );
        Some(Built {
            card,
            target,
            character: geometry.map(Arc::new),
            idle,
            uv,
        })
    }
}
