//! The backdrop scene: the chapter's environment and the one character
//! standing in it, the creation preview's look, and the idle a standing
//! character plays.

use eden_client::agent_model::pregame_idle::PregameIdle;
use eden_client::{CharacterCard, PieceDye, PregameCharacters, PregameLoader};
use eden_render::ui_viewport::UiViewports;
use eden_render::{RenderError, Scene, SceneCamera, ScenePose, Subject};
use eden_ui::game::screens::BACKDROP;

use super::backdrop_files;
use super::camera::{CameraMode, CharHeights, OrbitCamera, ROSTER_SCALE, fixed_camera_fov_y};
use super::{BACKDROP_TEXTURE, DIRECTOR_ENV, EFFECTS_ASPECT, GAME_DAT_ENV, director_on, report};
pub(crate) use crate::create_look::create_doll_card;
pub(crate) use crate::create_look::{CreateLook, create_slot_card};
use crate::doll_draw::siblings::Siblings;
use crate::pregame_scene::{
    FRAME_ON, GAME_UP, VIEW_AXIS, chapter_clear_colour, chapter_fov_y_radians,
    light_by_character_zone, load_environment, scene_rig, upload_character_textures,
};
use crate::ui_viewport_scene::{Loading, Preloaded};

/// The backdrop scene: the chapter's environment and at most one character.
pub(super) struct Backdrop {
    /// The open archive, for the character a selection asks for and the
    /// card faces.
    pub(super) loader: PregameLoader,
    /// The card whose character stands in the scene and its [`Look`] (`None`
    /// past the roster); `None`: nobody. A new roster with another look at
    /// that index stands again.
    drawn: Option<(usize, Option<Look>)>,
    /// Where every character stands: the chapter's character placement
    /// (`eden_client::CharacterPlacement`), or the model origin where none
    /// loads.
    at: [f32; 3],
    /// The pregame orbit camera.
    pub(super) camera: OrbitCamera,
    /// Chapter 1's login camera (`eden_client::DirectorTrack`): the client
    /// draws the login screen (camera mode 0) through it instead of the
    /// orbit; `None` on Chapters 2–4.
    director: Option<eden_client::DirectorTrack>,
    /// Chapter 1's login orbit anchor while the director camera is gated
    /// off: the pre-stand-point one (see `Backdrop::load`).
    login_anchor: Option<[f32; 3]>,
    /// The last frame drew through [`Self::director`]: leaving it snaps the
    /// orbit to its targets.
    on_director: bool,
    /// The standing character's heights (the height range); `None`: nobody.
    pub(super) standing: Option<CharHeights>,
    /// The standing character's idle; `None`: it stands still.
    idle: Option<StandingIdle>,
    /// The standing character's animated texture stages,
    /// stepped each frame as a world agent's (`crate::uv_scroll::UvScroll`).
    character_uv: crate::uv_scroll::UvScroll,
    /// The drawn models' flames and cloth
    /// (`eden_client::scene::effects`), on the map props' clock.
    pub(super) effects: crate::prop_clock::PropClock,
    /// The first frame's sprite count is logged.
    effects_reported: bool,
    /// The chapter drawn, for the character zone a newly stood character is
    /// lit by (`pregame_scene::light_by_character_zone`).
    chapter_pref: u32,
    /// A headless shot's clock (`EDEN_ANIM_T`), held again before every
    /// frame's [`crate::prop_clock::PropClock::animate`]: that call takes
    /// the hold for one frame, and the shot's later frames otherwise ran
    /// the effects and scroll clocks on the wall clock. `None` in the
    /// window, which keeps the live clock.
    pub(super) shot_time: Option<f32>,
    /// Seconds since the load, the chapter's water clock
    /// (`crate::pregame_water`; a shot holds [`Self::shot_time`]).
    water_seconds: f32,
    /// The scene models' light animation, the
    /// omni list it writes over, and the chapter ambient the rig is rebuilt
    /// with when a light changes.
    lights: (
        eden_client::scene::light_anim::SceneLightAnims,
        Vec<eden_client::scene::geometry::SceneOmniLight>,
        Option<[f32; 3]>,
    ),
    /// The chapter's parts scaled to the standing character.
    scaled: Vec<crate::pregame_scene::CharacterScaled>,
}

/// The backdrop's asset chain: Eden's container at `root` (`None`: the
/// default one) first, the archive `game_dat` behind it, either alone, and no
/// network arm. `None`, reported, when there is neither or one will
/// not open. `source_name` says which one draws.
pub(crate) fn backdrop_loader(
    root: Option<&std::path::Path>,
    game_dat: Option<&std::path::Path>,
) -> Option<PregameLoader> {
    match PregameLoader::open_container_then_legacy(root, game_dat) {
        Ok(loader) => {
            report(&format_args!(
                "backdrop assets from {}",
                loader.source_name()
            ));
            Some(loader)
        }
        Err(error) => {
            report(&format_args!(
                "no container and no {GAME_DAT_ENV}, or one will not open; no backdrop: {error}"
            ));
            None
        }
    }
}

impl Backdrop {
    /// Loads the chapter's scene ([`backdrop_files::take`]) and the roster's
    /// first character out of Eden's container and `EDEN_GAME_DAT` (either
    /// alone) into viewport scene [`BACKDROP`]; `Ok(None)` when there is
    /// neither or one will not open (reported). No fall-back to the file
    /// service.
    ///
    /// The first character is loaded whatever the screen: where it stands
    /// is the camera's anchor, on login too (where [`Self::stand`] removes it).
    ///
    /// # Errors
    ///
    /// A GPU condition from an upload.
    #[allow(clippy::too_many_lines, reason = "one scene load, step by step")]
    #[allow(clippy::similar_names, reason = "the load and what it loaded")]
    pub(super) fn load(
        viewports: &mut UiViewports,
        chapter_pref: u32,
        roster: &PregameCharacters,
    ) -> Result<Option<Self>, RenderError> {
        let game_dat = crate::launcher::profile::game_dat();
        let Some(loader) = backdrop_loader(None, game_dat.as_deref()) else {
            return Ok(None);
        };
        let (files, character) = std::thread::scope(|scope| {
            let character = scope.spawn(|| loader.character(roster.characters().first()));
            let files = backdrop_files::take(&loader, chapter_pref);
            (files, backdrop_files::joined(character.join()))
        });
        let environment = &files.scene;
        // The models whose lights animate, stepped in `aim`.
        let lights = (
            environment.light_anims().clone(),
            environment.omni_lights().to_vec(),
            environment.ambient(),
        );
        if !lights.0.is_empty() {
            report(&format_args!(
                "chapter pref {chapter_pref}: lights animate on models {:?}",
                lights.0.file_ids()
            ));
        }
        let rig = scene_rig(
            chapter_pref,
            environment.ambient(),
            environment.omni_lights(),
        );
        // The backdrop's own lights, for the chapter comparisons.
        report(&format_args!(
            "chapter pref {chapter_pref}: ambient {:?}, omni lights (at, rgb, intensity, far) {:?}",
            environment.ambient(),
            environment.omni_lights()
        ));
        // The backdrop fills its slot with the chapter's sky (the
        // frame's clear), so it can draw off the UI pass at the world's MSAA
        // and render scale (`UiViewports::set_slot_offscreen`).
        viewports.set_slot_clear(BACKDROP.0, Some(chapter_clear_colour(chapter_pref)));
        viewports.set_slot_offscreen(BACKDROP.0, Some(BACKDROP_TEXTURE));
        let scene = viewports.add_scene(
            BACKDROP.0,
            SceneCamera {
                up: GAME_UP,
                axis: VIEW_AXIS,
                fov_y_radians: chapter_fov_y_radians(chapter_pref),
            },
            rig,
        )?;
        // The chapter's post-process bloom, set grey, over the backdrop and the
        // character, as drawn with post effects off.
        scene.set_post_grey(eden_client::pregame_post_grey(chapter_pref));
        let (scrolling, posed, scaled) = load_environment(scene, chapter_pref, environment)?;
        let geometry = character
            .as_ref()
            .ok()
            .filter(|geometry| !geometry.is_empty());
        let placement = loader.character_placement(chapter_pref).map(|p| p.position);
        let at = placement.unwrap_or([0.0; 3]);
        let mod2x = eden_client::pregame_scene(chapter_pref).mod2x();
        let (ids, character_uv) = load_character(scene, geometry, Some(0), (at, mod2x))?;
        light_by_character_zone(scene, (geometry, &ids), chapter_pref);
        let idle = geometry
            .and(roster.characters().first())
            .and_then(|card| StandingIdle::load(&loader, Some(card), ids));
        // The chapter's pipelines, built with the load rather than by the
        // first frame.
        scene.prepare_pipelines()?;
        // The derived camera until the first `aim` (a pose that fails
        // `Scene::record`'s checks never reaches here: `aim` builds it).
        scene.frame_on(FRAME_ON);
        let director = director_on(std::env::var(DIRECTOR_ENV).ok().as_deref())
            .then(|| loader.director_track(chapter_pref))
            .flatten();
        // The anchor is the placement;
        // without one, where the character stands.
        let anchor = placement.unwrap_or_else(|| {
            scene
                .subject_bounds(Subject::Character)
                .map_or([0.0; 3], standing_point)
        });
        // With the director camera gated off (`DIRECTOR_ENV`), Chapter 1's
        // login keeps an orbit about where the character stands at the model
        // origin. A stand-in: the client never draws that login through the
        // orbit.
        let login_anchor = (director.is_none()
            && eden_client::pregame_scene(chapter_pref).camera.is_some())
        .then(|| {
            scene
                .subject_bounds(Subject::Character)
                .map_or([0.0; 3], |b| {
                    let p = standing_point(b);
                    [p[0] - at[0], p[1] - at[1], p[2] - at[2]]
                })
        });
        let standing = geometry
            .zip(roster.characters().first())
            .map(|(g, card)| CharHeights::measure(g, card.appearance_word, ROSTER_SCALE));
        let mut camera = OrbitCamera::new(anchor);
        if let Some(h) = standing {
            camera.set_heights(h);
        }

        // The drawn models' clouds and cloth; a
        // shot primes them to `EDEN_ANIM_T` (`prop_clock::shot_time`).
        let loaded = files.effects.clone();
        let per_model: Vec<(usize, usize, usize)> = loaded
            .models()
            .map(|m| (m.clouds().len(), m.lightnings().len(), m.cloths().len()))
            .collect();
        report(&format_args!(
            "scene effects: {} instances; per model (clouds, lightning, cloth): {per_model:?}",
            loaded.instance_count()
        ));
        let mut effects = crate::prop_clock::PropClock::effects_only(loaded);
        // The backdrop's scrolling textures run on the same frame clock as its
        // effects.
        effects.set_uv(scrolling);
        // And its moving models' poses (Chapter 3's swordfish).
        effects.set_scene_poses(environment.animation().clone(), posed);
        // Chapter 4's breath on the first character (the
        // decals are loaded at its scale, `ROSTER_SCALE`).
        if let Some(geometry) = geometry {
            let _moved = eden_client::scene::effects::place_breath(
                effects.effects_mut(),
                chapter_pref,
                geometry,
                at,
                ROSTER_SCALE,
            );
        }
        // Chapters 2 and 3's water (`crate::pregame_water`).
        crate::pregame_water::load(viewports, BACKDROP.0, files.water.as_ref(), chapter_pref);
        let mut backdrop = Self {
            loader,
            drawn: Some((0, roster.characters().first().map(look))),
            at,
            camera,
            director,
            on_director: false,
            login_anchor,
            standing,
            idle,
            character_uv,
            effects,
            effects_reported: false,
            chapter_pref,
            shot_time: None,
            water_seconds: 0.0,
            lights,
            scaled,
        };
        if std::env::var_os(crate::prop_clock::ANIM_T_ENV).is_some() {
            match crate::prop_clock::shot_time() {
                Ok(seconds) => backdrop.hold(viewports, seconds),
                Err(error) => report(&format_args!("{error}")),
            }
        }
        Ok(Some(backdrop))
    }

    /// Holds every clock of a backdrop just loaded at `seconds` (a shot's
    /// `EDEN_ANIM_T`): its picture is then a function of its inputs.
    pub(super) fn hold(&mut self, viewports: &mut UiViewports, seconds: f32) {
        self.shot_time = Some(seconds);
        self.effects.hold_at(seconds);
        // The login camera held at the same point of its clip.
        if let Some(track) = self.director.as_mut() {
            track.advance(seconds);
        }
        // The translated passes' `grTime` too (the aurora's layers), as a
        // map shot's (`Scene::hold_clock`).
        if let Some(scene) = viewports.scene(BACKDROP.0) {
            scene.hold_clock(Some(seconds));
        }
    }

    /// Moves the camera one frame toward `mode`'s targets (`dt` seconds;
    /// `snap`: at rest at once) and poses the scene there. `slots` are the
    /// frame's 3D slots: the director camera's projection takes the
    /// backdrop's aspect ([`fixed_camera_fov_y`]).
    pub(super) fn aim(
        &mut self,
        viewports: &mut UiViewports,
        slots: &[eden_ui::game::GameViewport],
        mode: CameraMode,
        (dt, snap): (f32, bool),
    ) {
        // Chapter 1's login screen draws through its director camera
        // (`eden_client::scene::camera`); the orbit draws everything else.
        let director = match self.director.as_mut() {
            Some(track) if mode == CameraMode::Login => {
                if self.shot_time.is_none() {
                    track.advance(dt);
                }
                Some(track.view())
            }
            _ => None,
        };
        if snap || (self.on_director && director.is_none()) {
            self.camera.snap(mode);
        } else {
            self.camera.step(mode, dt);
        }
        self.on_director = director.is_some();
        if let Some(scene) = viewports.scene(BACKDROP.0) {
            let orbit = match self.login_anchor {
                Some(anchor) if mode == CameraMode::Login => self.camera.pose_about(anchor),
                _ => self.camera.pose(),
            };
            let (pose, fov_y) = director.map_or_else(
                || (orbit, self.camera.fov_y()),
                |(eye, target, fov)| (ScenePose { eye, target }, fixed_camera_fov_y(fov, slots)),
            );
            scene.set_pose(Some(pose));
            scene.set_fov_y_radians(fov_y);
            // The chapter's wind reaches the character's cloth too.
            let wind = self.effects.wind_force();
            if let Some(idle) = self.idle.as_mut() {
                idle.advance(scene, dt, self.at, wind);
            }
            self.character_uv
                .advance(scene, (dt, self.shot_time), |_, _| true, |_| None);
            if let Some(seconds) = self.shot_time {
                self.effects.hold_at(seconds);
            }
            // Every drawn model's emitters and cloth run. The aspect only culls
            // posed props (none here); the chapter's mod2x as
            // `load_environment`'s stages.
            self.effects.animate(
                scene,
                (pose.eye, pose.target),
                (EFFECTS_ASPECT, fov_y),
                &|_| true,
            );
            // Each model's light animation runs at its sequence time; a changed
            // light rebuilds the rig.
            let (anims, omni, ambient) = &mut self.lights;
            if !anims.is_empty() {
                match self.shot_time {
                    Some(seconds) => anims.hold(seconds),
                    None => anims.advance(dt),
                }
                if anims.apply(omni) {
                    let rig = scene_rig(self.chapter_pref, *ambient, omni);
                    if let Err(error) = scene.set_rig(rig) {
                        report(&format_args!("animated scene lights not applied: {error}"));
                    }
                }
            }
            let mod2x = eden_client::pregame_scene(self.chapter_pref).mod2x();
            self.effects.feed_effects(scene, pose.eye, mod2x, None);
            if !self.effects_reported {
                self.effects_reported = true;
                report(&format_args!(
                    "scene effects: {} cloud sprites at the first frame",
                    self.effects.effect_sprites(pose.eye)
                ));
            }
        }
        // The water's clock.
        self.water_seconds += dt;
        let seconds = self.shot_time.unwrap_or(self.water_seconds);
        crate::pregame_water::advance(viewports, BACKDROP.0, seconds);
    }

    /// Makes card `wanted` the one standing (`None`: nobody, the login
    /// screen), from `preloaded(card)` (its geometry and idle, which the card
    /// preload loads off the frame); asked only while the card is not the one
    /// standing. Nobody stands while it is coming, for a card past the
    /// roster, or for one whose character will not decode.
    ///
    /// # Errors
    ///
    /// A GPU condition from an upload.
    pub(super) fn stand(
        &mut self,
        viewports: &mut UiViewports,
        roster: &PregameCharacters,
        wanted: Option<usize>,
        preloaded: impl FnOnce(usize) -> Loading<Preloaded>,
    ) -> Result<(), RenderError> {
        let target = wanted.map(|card| (card, roster.characters().get(card).map(look)));
        if target == self.drawn {
            return Ok(());
        }
        let Some(scene) = viewports.scene(BACKDROP.0) else {
            return Ok(());
        };
        let ready = wanted.map(|card| (card, preloaded(card)));
        // Until it is there, never the one before under the new name.
        if self.drawn.take().is_some() {
            scene.clear_subject(Subject::Character);
            self.standing = None;
            self.idle = None;
        }
        match ready {
            None | Some((_, Loading::Coming)) => {}
            Some((card, decoded)) => {
                match decoded {
                    Loading::Ready((geometry, idle)) if !geometry.is_empty() => {
                        let mod2x = eden_client::pregame_scene(self.chapter_pref).mod2x();
                        let (ids, uv) =
                            load_character(scene, Some(&*geometry), Some(card), (self.at, mod2x))?;
                        self.character_uv = uv;
                        light_by_character_zone(scene, (Some(&*geometry), &ids), self.chapter_pref);
                        self.follow_character(scene, &geometry, ROSTER_SCALE);
                        self.idle = idle.and_then(|clip| StandingIdle::new(clip, ids));
                        // Usually the preload's cards built these already.
                        scene.prepare_pipelines()?;
                        let word = roster
                            .characters()
                            .get(card)
                            .map_or(0, |c| c.appearance_word);
                        let heights = CharHeights::measure(&geometry, word, ROSTER_SCALE);
                        self.standing = Some(heights);
                        self.camera.set_heights(heights);
                    }
                    // Nobody, as for an empty card: never the previous
                    // character, and not the placeholder prism.
                    _ => tracing::warn!(
                        card,
                        "pregame ui: the card's character will not decode; nobody stands"
                    ),
                }
                // Nothing to compare against next frame: stop asking.
                self.drawn = target;
            }
        }
        Ok(())
    }

    /// What the chapter does when a character is set: its shadow decal takes the
    /// character's `scale`, and Chapter 4's breath moves onto the character's breath
    /// point (`eden_client::scene::effects::place_breath`).
    fn follow_character(
        &mut self,
        scene: &mut Scene,
        geometry: &eden_client::CharacterGeometry,
        scale: f32,
    ) {
        for part in &self.scaled {
            let _live = part.scale_to(scene, scale);
        }
        let _moved = eden_client::scene::effects::place_breath(
            self.effects.effects_mut(),
            self.chapter_pref,
            geometry,
            self.at,
            scale,
        );
    }

    /// Makes the creation slot's `card` the one standing: rebuilt on every
    /// look change (the in-place update of face, hair, skin and
    /// height, is a later optimisation).
    ///
    /// # Errors
    ///
    /// A GPU condition from an upload.
    pub(super) fn stand_create(
        &mut self,
        viewports: &mut UiViewports,
        card: &CharacterCard,
    ) -> Result<(), RenderError> {
        let target = Some((CREATE_SLOT, Some(look(card))));
        if target == self.drawn {
            return Ok(());
        }
        let Some(scene) = viewports.scene(BACKDROP.0) else {
            return Ok(());
        };
        let decoded = self.loader.character(Some(card));
        scene.clear_subject(Subject::Character);
        self.standing = None;
        // The creation preview stands still.
        self.idle = None;
        match decoded {
            Ok(geometry) if !geometry.is_empty() => {
                // The appearance height.
                let scale = eden_client::ui_creation::appearance_scale(card.appearance_word);
                let (atlases, uploaded) = upload_character_textures(scene, &geometry)?;
                let (_, _, ids) = crate::pregame_scene::load_character_parts_with_ids(
                    scene,
                    &geometry,
                    (&atlases, &uploaded),
                    (self.at, scale),
                    eden_client::pregame_scene(self.chapter_pref).mod2x(),
                )?;
                // The creation doll is lit by the character zone, as on
                // character select.
                light_by_character_zone(scene, (Some(&geometry), &ids), self.chapter_pref);
                self.follow_character(scene, &geometry, scale);
                scene.prepare_pipelines()?;
                let heights = CharHeights::measure(&geometry, card.appearance_word, scale);
                self.standing = Some(heights);
                self.camera.set_heights(heights);
            }
            _ => tracing::warn!("pregame ui: the creation look will not decode; nobody stands"),
        }
        self.drawn = target;
        Ok(())
    }
}

/// What selects a card's character geometry (appearance word, worn items,
/// dyes; `CardThumbnails` keys its roster by the same): never the name.
type Look = (u32, Vec<u16>, Vec<PieceDye>);

/// [`Backdrop::drawn`]'s card index for the creation slot: past any roster.
const CREATE_SLOT: usize = usize::MAX;

/// Card `card`'s [`Look`].
fn look(card: &CharacterCard) -> Look {
    (card.appearance_word, card.worn.clone(), card.dye.clone())
}

/// Loads `geometry` (or the placeholder prism, at the origin) as the scene's
/// character, standing at `at`, its programs under the chapter's `mod2x`.
///
/// # Errors
///
/// A GPU condition from an upload.
fn load_character(
    scene: &mut Scene,
    geometry: Option<&eden_client::CharacterGeometry>,
    card: Option<usize>,
    (at, mod2x): ([f32; 3], bool),
) -> Result<(Vec<Option<eden_render::PartId>>, crate::uv_scroll::UvScroll), RenderError> {
    if let Some(geometry) = geometry {
        let (atlases, uploaded) = upload_character_textures(scene, geometry)?;
        // The ids, for the idle's per-frame pose;
        // and its animated texture stages.
        let (textured, posed, ids, uv) = crate::pregame_scene::load_character_parts_with_uv(
            scene,
            geometry,
            (&atlases, &uploaded),
            (at, 1.0),
            mod2x,
        )?;
        tracing::info!(
            card = ?card,
            parts = geometry.len(),
            textured,
            posed,
            "pregame ui: the backdrop character"
        );
        Ok((ids, uv))
    } else {
        scene.load_placeholder()?;
        tracing::info!("pregame ui: the backdrop character is the placeholder");
        Ok((Vec::new(), crate::uv_scroll::UvScroll::default()))
    }
}

/// The standing character's idle (`eden_client::agent_model::
/// pregame_idle`) and the scene parts it poses.
struct StandingIdle {
    clip: PregameIdle,
    ids: Vec<Option<eden_render::PartId>>,
    siblings: Option<Siblings>,
}

impl StandingIdle {
    /// `card`'s idle over `ids`, or `None` when it will not load or its
    /// parts are not the drawn geometry's.
    fn load(
        loader: &PregameLoader,
        card: Option<&CharacterCard>,
        ids: Vec<Option<eden_render::PartId>>,
    ) -> Option<Self> {
        Self::new(loader.character_idle(card, 0)?, ids)
    }

    /// `clip` over `ids`, or `None` when its parts are not the drawn
    /// geometry's.
    fn new(clip: PregameIdle, ids: Vec<Option<eden_render::PartId>>) -> Option<Self> {
        if clip.drawn_len() != ids.len() {
            tracing::warn!(
                model = clip.drawn_len(),
                drawn = ids.len(),
                "pregame ui: the idle's parts are not the drawn character's; it stands still"
            );
            return None;
        }
        let siblings = Siblings::of(clip.model());
        Some(Self {
            clip,
            ids,
            siblings,
        })
    }

    /// The loop moves `dt` on (its cloth in `wind`)
    /// and the parts take it.
    fn advance(&mut self, scene: &mut Scene, dt: f32, at: [f32; 3], wind: [f32; 3]) {
        self.clip.advance_in_wind(dt, wind);
        if let Some(palettes) = self.clip.drawn_palettes() {
            let parts = (self.ids.as_slice(), self.siblings.as_ref());
            let _ = crate::pregame_scene::pose_character(scene, parts, &palettes, at, 1.0);
        }
    }
}

/// Where a character whose bounds are `(min, max)` stands: the centre of its
/// footprint at its feet (`max.z`: −Z is up).
///
/// The fallback anchor where the chapter's character placement (action point
/// `0x8ebf`) is not available.
fn standing_point((min, max): ([f32; 3], [f32; 3])) -> [f32; 3] {
    [
        f32::midpoint(min[0], max[0]),
        f32::midpoint(min[1], max[1]),
        max[2],
    ]
}
