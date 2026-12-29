//! The map viewer's prop clock: binds `eden_client::props::animation` to the
//! scene's parts and poses the moving and billboard props every frame.
//!
//! **Upload.** A model posed per frame is uploaded **once**, as its template
//! parts, by `upload_map`'s ordinary loop; that upload is its first instance's
//! draw, and every other instance is `Scene::load_instance` of it -- same
//! device buffers, own palette. **Frame.** `aim_map` calls
//! [`PropClock::animate`]: the frame `dt`, the orbit's view direction, and
//! whether each map prop is in the client's working set this frame
//! (culled over 1536-unit cells within `ceil(min(view distance, 21504) / 1536)`
//! of the eye, through the horizon planes masked by the view's top-down
//! footprint; the always list appended, `agent_view::animate`). Only that set
//! is animated, so a prop out of it pauses (pose, clock, scroll, sounds,
//! occluder fade, and its effects' clouds, lightning and cloth, not drawn while
//! paused): one behind the camera or past the fog's view distance, not one
//! merely off the screen's edge. Each posed part goes to `Scene::set_posed`,
//! which moves its box with it so the scene culls it.
//!
//! `EDEN_ANIM_T=<seconds>` poses the headless shot at that clock (default 0).
//!
//! The dev menu's "Props" switch hides and shows the prop parts it keeps
//! ([`PropClock::show_props`]): Eden's own.

mod binding;
mod effects;
mod fires;
mod glows;
mod motion;
mod occlusion;
mod recolour;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use eden_client::agent_model::part_bound::RestBound;
use eden_client::props::animation::PropAnimation;
use eden_client::props::effects::PropEffects;

pub use eden_base::anim_time::ANIM_T_ENV;
#[cfg(test)]
use eden_base::anim_time::parse_time;

pub use eden_base::anim_time::shot_time;

use binding::{EffectStages, ModelBatches, Textured};
use motion::Cost;
use occlusion::{FolOcc, OccProp, occ_fade_on};
pub use recolour::{PROP_COLOR_ENV, TeamPaint};

/// The per-frame prop poses of the map on screen. Empty (and free) when the
/// map has nothing to pose.
#[derive(Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "four independent switches, not states of one thing"
)]
pub struct PropClock {
    animation: PropAnimation,
    /// The scene part of each instance's each part.
    ids: Vec<Vec<eden_render::PartId>>,
    last: Option<Instant>,
    /// A clock to jump to before the next pose (`EDEN_ANIM_T`).
    hold: Option<f32>,
    /// Where the last frame was held; `None` when it was not.
    held: Option<f32>,
    /// The Dev panel's "Freeze world": every step here is 0 s.
    frozen: bool,
    cost: Cost,
    /// The prop parts `upload_map` has loaded, in `MapProps::part` order.
    pending: Vec<eden_render::PartId>,
    /// The scrolling-texture parts, on the same frame clock.
    uv: eden_mapdraw::uv_scroll::UvScroll,
    /// The props' particle clouds and lightning, on the same frame clock.
    effects: PropEffects,
    /// The light each cloud of an instance stands in and is drawn before
    /// (`MapProps::clouds_in_light`), by instance and cloud.
    lit_clouds: BTreeMap<(usize, usize), std::sync::Arc<[eden_render::PartId]>>,
    /// The view the last [`PropClock::animate`] stepped them for
    /// (view-projection); `None`: no camera could be made of it.
    effects_view: Option<[f32; 16]>,
    /// `eden_mapdraw::particle_draw::dim_sprites`' share ([`PropClock::set_dim`]).
    dim: f32,
    /// Their materials' textures, by `.dat` id, and the stage mapper, made
    /// on the first [`PropClock::feed_effects`].
    effect_textures: BTreeMap<u32, eden_render::AtlasId>,
    /// The scene's frames do not submit queued atlases (a UI viewport's: the
    /// pregame scene, [`PropClock::effects_only`]), so the effect textures
    /// upload with a wait; a map's are queued (`effects::effect_texture`).
    upload_waits: bool,
    effect_stages: Option<EffectStages>,
    /// The map's `MapTerrain::halves_shader_light`, for the cloth and the
    /// foliage uploaded after the props.
    pub halves_shader_light: bool,
    /// Each effect model's batches, their materials resolved once
    /// ([`ModelBatches`]); rebuilt after [`PropClock::add_effects`].
    effect_batches: Vec<ModelBatches>,
    /// The props' cloth pieces, one layer model per effect model and one
    /// instance per prop with cloth (the baked map draws the rest).
    cloth: eden_render::agent::AgentLayer,
    /// Every prop part in the scene: each `MapProps::part`'s template and
    /// each instance copy [`PropClock::bind`] made.
    parts: Vec<eden_render::PartId>,
    /// The dev menu's "Props" off ([`PropClock::show_props`]): the parts it
    /// hid (a part hidden already, a refraction plane with no scene copy,
    /// is not among them and stays hidden).
    props_off: Option<Vec<eden_render::PartId>>,
    /// The last frame's CPU time in [`PropClock::animate`] and
    /// [`PropClock::feed_effects`] ([`PropClock::last_costs`]).
    spent: (Duration, Duration),
    /// The instance's `270 PropAnimation`s by tag, the last of each: the
    /// sequence id and flags the client keeps on the prop record and replays
    /// when the prop's model is created, so one that came before the map's
    /// props is applied at [`PropClock::bind`]. Kept across a bind; cleared by
    /// [`PropClock::clear_server_animations`].
    server: BTreeMap<u16, (u32, u32)>,
    /// Each posed instance's parts' `MapProps::part` templates, parallel to
    /// `ids` (their stage programs name the colour's blit slots).
    templates: Vec<Vec<usize>>,
    /// The bound at rest of each template in a band drawn back to front.
    sorted: BTreeMap<usize, RestBound>,
    /// The instance's `271 PropColor`s by tag, the last of each (the prop
    /// record's slot, replayed at [`PropClock::bind`] as the `270`s are).
    colours: BTreeMap<u16, u8>,
    /// The instance's `272 PropTeam`s by tag, the last of each, as
    /// the team's colour id when it came (replayed at [`PropClock::bind`] after
    /// the colours: the client applies the tabard instead of the colour).
    teams: BTreeMap<u16, TeamPaint>,
    /// The guild emblems rendered for a `272`'s blit-2 texture, by
    /// the caller's key.
    emblems: BTreeMap<u32, eden_render::AtlasId>,
    /// Each recoloured part's draw state before its colour, for the revert.
    recoloured: std::collections::HashMap<eden_render::PartId, Textured>,
    /// The recoloured texture copies, by `(file, colour)`.
    tints: BTreeMap<(u32, u8), eden_render::AtlasId>,
    /// Each recoloured part's translated (`DX9S`) swaps, `(model
    /// texture, copy)`, for the revert (`Scene::swap_dx9s_texture`).
    dx9s_swaps: std::collections::HashMap<
        eden_render::PartId,
        Vec<(eden_render::AtlasId, eden_render::AtlasId)>,
    >,
    /// The baked props the occluder fade tests, and when it
    /// last ran ([`PropClock::occlude`]).
    occ: Vec<OccProp>,
    occ_last: Option<Instant>,
    /// The scattered placements the foliage occluder fade
    /// tests ([`PropClock::bind_foliage`]), and when it last ran
    /// ([`PropClock::occlude_foliage`]). Cleared by [`PropClock::bind`].
    fol: Vec<FolOcc>,
    fol_last: Option<Instant>,
    /// A cinematic plays ([`PropClock::set_cinematic`]): no prop
    /// or foliage occludes.
    cinematic: bool,
    /// The explorer's offline-idle switch: the offline viewer's server-tagged
    /// props play their idle instead of their model's first sequence. `None` =
    /// off, the client's unset sequence (0): the idle hid model 28108's
    /// pedestal on 390278, which the game shows by default. Kept across a bind.
    idle_switch: Option<bool>,
    /// The placed sounds started since the last
    /// [`PropClock::take_sounds`] (bounded: [`effects::MAX_PENDING_SOUNDS`]).
    sounds: Vec<eden_client::props::effects::PropSound>,
    /// The ambient loops started since the last [`PropClock::take_sounds`]
    /// (`PropEffects::start_ambient_sounds`): never dropped, as the client
    /// starts each with its model; bounded by the props' ambient records,
    /// one start per prop pending at most ([`PropClock::start_ambient`]).
    ambient: Vec<eden_client::props::effects::PropSound>,
    /// The props whose running loops stop ([`PropClock::take_sound_stops`]),
    /// each once at most.
    ambient_stops: Vec<usize>,
    /// The meshes that burn and those that glow ([`PropClock::show_fires`]);
    /// `None` until the first frame in which they give light.
    burning: Option<(Vec<fires::Burning>, Vec<glows::Glowing>)>,
}

/// A prop's effects as the explorer's Effects section shows
/// them (eden-cli's `triage::prop_effects`).
///
/// The lamps are switched by `MapClock::prop_lamps` (`prop_lamps`), one item
/// by [`PropClock::set_prop_effect_item`]. The prop's
/// placed sounds are one [`EffectKind::Sounds`] row, switched per prop and
/// for every prop as the other kinds ([`PropClock::take_sounds`]).
///
/// [`EffectKind::Sounds`]: eden_client::props::effects::EffectKind::Sounds
#[derive(Debug, Clone)]
pub struct PropEffectsInfo {
    /// The prop's particle clouds, lightning bolts and sounds, each with its
    /// live count, whether it is on and why not.
    pub effects: Vec<eden_client::props::effects::EffectEntry>,
    /// The viewer-wide switches ([`PropClock::set_effect_kind`]).
    pub particles_on: bool,
    pub bolts_on: bool,
    /// The viewer-wide sounds switch.
    pub sounds_on: bool,
    /// The map's LITE lamps that light it: the client's per-draw selection
    /// over its box (up to 7, map order; `select_draw_lights`), as
    /// `(lamp index, the lamp)`.
    pub lights: Vec<(usize, eden_render::light::OmniLight)>,
}

/// Whether the occluder fade tests this frame: the switch is on
/// and no cinematic plays. A cinematic turns the prop fade and the zone fade
/// off, so every faded prop climbs back to opaque.
fn occ_fade_tests(cinematic: bool) -> bool {
    !cinematic && occ_fade_on()
}

impl std::fmt::Debug for EffectStages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EffectStages")
    }
}

impl PropClock {
    /// The map's scrolling-texture parts (`stage_map::StageMapper::uv`), set
    /// before [`PropClock::bind`] so its instance copies join them.
    pub fn set_uv(&mut self, uv: eden_mapdraw::uv_scroll::UvScroll) {
        self.uv = uv;
    }

    /// How many scrolling-texture parts the clock steps (a test's probe).
    #[cfg(any(test, feature = "test-support"))]
    pub fn scrolling(&self) -> usize {
        self.uv.len()
    }

    /// The scrolling-texture parts, taken out so a late group's stage mapper
    /// adds to them (`map_view::upload::upload_foliage`); give them back with
    /// [`PropClock::set_uv`].
    pub fn take_uv(&mut self) -> eden_mapdraw::uv_scroll::UvScroll {
        std::mem::take(&mut self.uv)
    }

    /// Whether a cinematic plays, each frame: while one does no
    /// prop or foliage occludes the camera ([`occ_fade_tests`]).
    pub const fn set_cinematic(&mut self, playing: bool) {
        self.cinematic = playing;
    }

    /// The scene part of `MapProps::part` template `template`, or, posed, of
    /// instance `instance`'s part `k`.
    pub fn part_id(
        &self,
        template: usize,
        posed: Option<(usize, usize)>,
    ) -> Option<eden_render::PartId> {
        match posed {
            Some((instance, k)) => self.ids.get(instance)?.get(k).copied(),
            None => self.parts.get(template).copied(),
        }
    }

    /// The dev menu's "Props" (`agent_view::DevSettings::props`, Eden's own):
    /// off hides every prop part, template and instance copy, and the props'
    /// cloth, and [`PropClock::feed_effects`] hands the scene no prop
    /// particles; on shows again exactly the parts it hid. The draw only: the
    /// load, the pick and the collision are untouched, so the switch is
    /// instant. A map load ([`PropClock::bind`]) starts shown.
    pub fn show_props(&mut self, scene: &mut eden_render::Scene, on: bool) {
        match (on, self.props_off.take()) {
            (true, Some(hidden)) => {
                for id in hidden {
                    let _live = scene.set_hidden(id, false);
                }
            }
            (false, None) => {
                let cloth = self
                    .effects
                    .cloth_poses()
                    .iter()
                    .flat_map(|pose| {
                        let id = u32::try_from(pose.instance).unwrap_or(u32::MAX);
                        self.cloth.parts_of(id).into_iter().map(|(_, part)| part)
                    })
                    .collect::<Vec<_>>();
                let hidden: Vec<eden_render::PartId> = self
                    .parts
                    .iter()
                    .copied()
                    .chain(cloth)
                    .filter(|&id| scene.is_hidden(id) == Some(false))
                    .collect();
                for &id in &hidden {
                    let _live = scene.set_hidden(id, true);
                }
                scene.set_prop_particles(Vec::new());
                self.props_off = Some(hidden);
            }
            (_, kept) => self.props_off = kept,
        }
    }

    /// The map's own rain and snow stopped from the next advance on, or
    /// falling again.
    pub const fn set_map_weather_hidden(&mut self, hidden: bool) {
        self.effects.set_map_weather_hidden(hidden);
    }

    /// The share of their colour the props' smoke and dust lose at this hour
    /// (`crate::day_clock::DayClock::dim`).
    pub const fn set_dim(&mut self, dim: f32) {
        self.dim = dim;
    }
}

#[cfg(test)]
mod tests {
    use eden_render::scene::particles::{
        ParticleBatch, ParticleVertex, SlotClamp, Sprite, SpriteShape,
    };

    /// A batch of `tfactor` with `sprites` sprites and `vertices` ribbon
    /// vertices, other state from `alt`.
    fn batch(tfactor: [u8; 4], alt: bool, (sprites, vertices): (usize, usize)) -> ParticleBatch {
        ParticleBatch {
            material: eden_render::StageMaterial {
                program: eden_render::StageProgram::LEGACY,
                textures: [None; eden_render::MAX_TSS_STAGES],
                tfactor,
                uv_transforms: eden_render::StageMaterial::NO_UV_TRANSFORMS,
            },
            clamp: if alt {
                SlotClamp {
                    u: 1,
                    ..SlotClamp::WRAP
                }
            } else {
                SlotClamp::WRAP
            },
            blend: None,
            depth_write: !alt,
            depth_test: true,
            alpha_test: alt.then_some(eden_render::AlphaTest {
                greater_equal: true,
                reference: 0.5,
            }),
            band: eden_render::DrawBand::OPAQUE,
            sprites: vec![
                Sprite {
                    centre: [1.0; 3],
                    size: 2.0,
                    colour: [9; 4],
                    uvs: [[0.0; 2]; 4],
                    shape: SpriteShape::Billboard,
                };
                sprites
            ],
            triangles: vec![
                ParticleVertex {
                    position: [3.0; 3],
                    colour: [7; 4],
                    uv: [0.5; 2],
                };
                vertices
            ],
            under: None,
        }
    }

    /// **A batch refilled from last frame's is what cloning the
    /// template gave**, its lists emptied with their allocations kept; with
    /// no batch left, a clone. A used batch of another material, clamp,
    /// depth write and alpha test, with sprites and ribbons, refilled for a
    /// template of none.
    ///
    /// Fails if a recycled batch keeps its own state or its sprites or ribbons,
    /// or its lists are replaced (the allocation lost).
    #[test]
    fn a_refilled_batch_is_the_templates_clone_with_kept_lists() {
        let template = batch(eden_render::StageMaterial::WHITE, false, (0, 0));
        let used = batch([1, 2, 3, 4], true, (40, 30));
        let (sprite_room, ribbon_room) = (used.sprites.capacity(), used.triangles.capacity());
        let mut spare = vec![used];
        let out = super::occlusion::refill_batch(&mut spare, &template);
        assert!(spare.is_empty());
        assert_eq!(format!("{out:?}"), format!("{:?}", template.clone()));
        assert_eq!(
            (out.sprites.capacity(), out.triangles.capacity()),
            (sprite_room, ribbon_room),
            "the recycled lists"
        );
        let fresh = super::occlusion::refill_batch(&mut spare, &template);
        assert_eq!(format!("{fresh:?}"), format!("{template:?}"));
    }
    use super::binding::slots_by_blit;
    use super::occlusion::{outside_frustum, unseen};
    use super::parse_time;
    use super::recolour::{BLIT_COLOUR_FIRST, BLIT_COLOUR_THEN, parse_prop_colours};

    /// **WHAT IS CUT OUT AND SHOWS ITS TEXTURE IS DARKENED BY NIGHT**: leaves,
    /// stones, charred wood, but nothing of a model that has something that
    /// adds, as the rubble of the second map. **SO IS SMOKE** that gives no
    /// light: the steam of the first map, the smoke of the third, but neither
    /// its camp fires' glow and smoke nor its glints and drops. **SNOW IS BY
    /// HALF**, the flakes of the last two maps.
    ///
    /// Fails with `adds`, `see_through`, the flame, the size, the blend or
    /// `pale` not asked, or snow by the whole.
    #[test]
    fn leaves_and_smoke_are_darkened_and_fires_are_not() {
        type Loaded = (
            eden_client::map_content::geometry::MapProps,
            eden_client::map_content::foliage::draw::MapFoliage,
        );
        let Some(path) = eden_core::retail::game_dat_path() else {
            assert!(
                std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
                "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is not set"
            );
            println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT not set");
            return;
        };
        let maps = eden_client::map_content::geometry::MapLoader::open_legacy_archive(&path)
            .expect("the archive opens");
        let plants =
            eden_client::map_content::foliage::draw::FoliageLoader::open_legacy_archive(&path)
                .expect("the archive opens");
        let load = |file: u32| (maps.props(file), plants.foliage(file));
        let rubble = load(10682);
        let taken = |(props, foliage): &Loaded, night: f32| {
            let models = props.effects().models().chain(foliage.effects().models());
            let taken = models.flat_map(|model| {
                let own = model.clouds().iter().map(|cloud| &cloud.look.stages);
                own.zip(super::binding::by_night(model, true))
            });
            taken
                .filter_map(|(own, program)| Some((own.get(true).ok()?.clone(), program?)))
                .filter(|(_, (_, share))| share.to_bits() == night.to_bits())
                .map(|(mut own, (program, _))| {
                    assert_eq!(program.stages[0].colour.d3d_op, 4, "{program:?}");
                    // Its alpha, its place and its texture are its own.
                    own.stages[0].colour = program.stages[0].colour;
                    assert_eq!(program, own);
                    program.textures[0].expect("a picture")
                })
                .collect::<std::collections::BTreeSet<u32>>()
        };
        let things = |map: &Loaded| taken(map, 1.0);
        let stones_wood_and_leaves = [16559, 33693, 112_546, 112_722, 112_724];
        let steam = [
            8386, 8399, 51217, 112_348, 112_877, 112_879, 112_972, 112_986,
        ];
        let both = stones_wood_and_leaves.into_iter().chain(steam);
        assert_eq!(things(&load(113_021)), both.collect());
        let smoke = [108_373, 141_809, 288_836, 291_267, 316_828];
        assert_eq!(things(&load(291_338)), smoke.into());
        assert_eq!(things(&rubble), [33265, 35991].into());
        let snow = |map: &Loaded| taken(map, 0.5);
        assert_eq!(snow(&rubble), [].into());
        assert_eq!(snow(&load(12244)), [51738].into());
        assert_eq!(snow(&load(289_087)), [319_290].into());
    }

    /// **BY DAY A LEAF IS DRAWN AS IT ALWAYS WAS**, and so without a day: by
    /// its own material. By night only its colour is darker.
    ///
    /// Fails with a material without a dim, or the alpha dimmed.
    #[test]
    fn a_thing_is_dimmed_only_by_night() {
        let thing = eden_render::StageMaterial {
            program: eden_render::StageProgram::LEGACY,
            textures: [None; eden_render::MAX_TSS_STAGES],
            tfactor: eden_render::StageMaterial::WHITE,
            uv_transforms: eden_render::StageMaterial::NO_UV_TRANSFORMS,
        };
        assert_eq!(super::binding::dimmed(&thing, 0.0), None);
        let dark = super::binding::dimmed(&thing, 0.6).expect("the night");
        assert_eq!(dark.tfactor, [102, 102, 102, 255]);
        let tfactor = thing.tfactor;
        assert_eq!(eden_render::StageMaterial { tfactor, ..dark }, thing);
    }

    /// **`EDEN_PROP_COLOR` READS `<tag>:<colour>` PAIRS**, skipping a
    /// malformed one. Fails if a pair is swapped or a bad item stops the rest.
    /// **NO PROP OCCLUDES WHILE A CINEMATIC PLAYS** (prop and zone fading both
    /// switched off), whatever the switch; a cleared cinematic leaves the
    /// switch to decide. **Fails if** the cinematic flag is ignored or
    /// inverted.
    #[test]
    fn no_prop_occludes_while_a_cinematic_plays() {
        assert!(!super::occ_fade_tests(true));
        assert_eq!(super::occ_fade_tests(false), super::occ_fade_on());
        let mut clock = super::PropClock::default();
        clock.set_cinematic(true);
        assert!(clock.cinematic);
        clock.set_cinematic(false);
        assert!(!clock.cinematic);
    }

    #[test]
    fn the_offline_prop_colours_parse() {
        assert_eq!(
            parse_prop_colours("19548:7, 22919:2,bad,1:"),
            [(19548, 7), (22919, 2)]
        );
    }

    /// **A COLOUR TARGET ANSWERS BLIT 2 FROM ITS FIRST LIST AND BLIT 1 FROM
    /// ITS SECOND** (the order the client reads them in). Fails if the lists are swapped: blit
    /// 1's slots taken for a model asking blit 2.
    #[test]
    fn a_colour_target_answers_by_blit() {
        let by_blit = [vec![(2, 20)], vec![(1, 10)]];
        assert_eq!(slots_by_blit(&by_blit, BLIT_COLOUR_FIRST), [(2, 20)]);
        assert_eq!(slots_by_blit(&by_blit, BLIT_COLOUR_THEN), [(1, 10)]);
    }

    /// **A CLOTH'S DYED LAYER IS FOUND WHERE ITS SHADER ALONE READS IT**: a
    /// guild battle banner's fabric is layer 0 and names no blit, the layer
    /// that takes the colour is layer 1 on blit 2. A file the stage program
    /// already gives is not listed again. Fails if such a banner keeps its own
    /// red whatever the server says.
    #[test]
    fn a_program_names_the_layer_that_takes_the_colour() {
        let banner = ([Some(10), Some(20)], [None, Some(BLIT_COLOUR_FIRST)]);
        let files = |blit, staged: &[(u8, u32)]| {
            super::binding::program_files((&banner.0, &banner.1), blit, staged)
        };
        assert_eq!(files(BLIT_COLOUR_FIRST, &[]), [20]);
        assert_eq!(files(BLIT_COLOUR_THEN, &[]), [0_u32; 0]);
        assert_eq!(files(BLIT_COLOUR_FIRST, &[(1, 20)]), [0_u32; 0]);
    }

    /// **`EDEN_ANIM_T` TAKES SECONDS AND REFUSES NONSENSE.** Fails on a
    /// negative or NaN clock (a prop posed before its sequence starts).
    #[test]
    fn the_shot_clock_is_non_negative_seconds() {
        assert_eq!(parse_time("1.5"), Ok(1.5));
        assert_eq!(parse_time(" 0 "), Ok(0.0));
        assert!(parse_time("-1").is_err());
        assert!(parse_time("NaN").is_err());
        assert!(parse_time("soon").is_err());
    }

    /// **THE PAUSE TEST CULLS WHAT THE SCENE CULLS.** A camera at the origin
    /// looking down `+y`: a box ahead is kept, one behind or far to the side
    /// is culled. Fails with a plane sign flipped or the wrong corner.
    #[test]
    fn a_box_behind_or_beside_the_camera_is_outside() {
        let camera = eden_render::camera::camera(
            [0.0; 3],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, -1.0],
            std::f32::consts::FRAC_PI_6,
            4.0 / 3.0,
            1.0,
            1000.0,
        )
        .expect("a camera");
        let m = camera.to_col_major_array();
        assert!(!outside_frustum(
            &m,
            ([-1.0, 99.0, -1.0], [1.0, 101.0, 1.0])
        ));
        assert!(outside_frustum(
            &m,
            ([-1.0, -101.0, -1.0], [1.0, -99.0, 1.0])
        ));
        assert!(outside_frustum(
            &m,
            ([500.0, 99.0, -1.0], [510.0, 101.0, 1.0])
        ));
        // Straddling the edge is kept (conservative).
        assert!(!outside_frustum(
            &m,
            ([-500.0, 99.0, -1.0], [500.0, 101.0, 1.0])
        ));
        // The feed leaves out what is known to lie outside, nothing else.
        let behind = Some(([-1.0, -101.0, -1.0], [1.0, -99.0, 1.0]));
        assert!(unseen(Some(&m), behind));
        assert!(!unseen(
            Some(&m),
            Some(([-1.0, 99.0, -1.0], [1.0, 101.0, 1.0]))
        ));
        assert!(!unseen(Some(&m), None));
        assert!(!unseen(None, behind));
    }
}
