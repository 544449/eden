//! A map's placed props that carry particle clouds, lightning or cloth: each
//! instance runs them as an agent's model does (`agent_model::clouds`,
//! `agent_model::lightning`, `agent_model::cloth`), on the prop's own clock,
//! the cloth in the map's wind (`crate::map_content::wind`). The baked map draws the
//! prop's geosets; its cloth pieces are drawn from here
//! ([`PropEffects::cloth_poses`]).
//!
//! A prop's emitters and bolts animate as an agent's model's do; the prop's
//! clock is the jittered tick step (`props::animation`; a pregame scene's is
//! the frame's own, [`PropEffects::with_steady_clock`]), its sequence the
//! prop's first (`SequencePlayback::default_for_prop`), its action points
//! placed under the instance's placement matrix.
//!
//! A map prop out of the working set
//! (`crate::map_content::vis::MapVis::working_cells`) pauses and is not drawn.
//! The caller names the kept props ([`PropEffects::advance_in`]'s `kept`); a
//! paused instance keeps its particles and resumes where it stopped. Eden's
//! choice: each instance seeds its own random streams by prop index.
//!
//! **Per-frame cost**: a model whose skeleton poses the same at every tick
//! (`pose_is_static`) keeps each instance's action points and palettes from
//! its first advance instead of composing the pose again every frame, and the
//! visibility tracks are parsed once per model per frame, not once per
//! instance.
//!
//! **Clouds that ride.** A cloud's particles live in the space of the slot it
//! is drawn under ([`AgentModel::clouds_ride`]), so the slot's whole matrix
//! acts on them: a prop placed at half size has a flame half as high and
//! wide, one placed turned lets its smoke drift the turned way, and what is
//! in the air moves with a slot that moves (the snow whose slot turns). The
//! instance's clouds are stepped in their slots
//! ([`CloudSims::advance_framed`]). A cloud under no transform is kept in
//! world space, at the size its file gives.
//!
//! **Scattered (Zones) emitters** -- the rain and the ground splashes a map
//! scatters as foliage (`crate::map_content::foliage`) -- carry a keep radius
//! ([`PlacedEffect::keep`]): a scattered prop exists only inside that radius
//! of the camera, so an instance outside it neither advances nor draws, and
//! starts afresh when the camera brings it back in (assumed: with no
//! particles).
//!
//! Inside its keep radius a scattered emitter also **pauses while unseen**. A
//! paused instance keeps its particles, is not drawn and resumes where it
//! stopped. The test is the emitter's chunk rect against the view's top-down
//! [`Footprint`]. OURS: the live particles' box (x and y) counts too, so a
//! cloud whose sprites drift into view past its chunk keeps running rather
//! than freezing at the screen edge. Terrain does not hide an emitter here.

mod footprint;
mod in_light;

pub use footprint::Footprint;
pub use in_light::{CloudInLight, LightPart};

use std::sync::Arc;

use eden_assets::animation::vis::VisTracks;
use eden_assets::model::{PROP_DEFAULT_FLAGS, PoseMatrix, SequencePlayback};
use eden_particles::clock::TICK_SECONDS;
use eden_particles::{EmitterTransform, MsvcRand};
use eden_store::AssetSource;

use crate::agent_model::AgentModel;
use crate::agent_model::cloth::ClothSim;
use crate::agent_model::clouds::{
    CloudDraw, CloudFrames, CloudSims, CloudSprites, ModelCloud, VisFrame, union,
};
use crate::agent_model::crossfade::Clip;
use crate::agent_model::emitter_vertices::PartVertices;
use crate::agent_model::lightning::{BoltVertex, LightningSim};
use crate::agent_model::workers::{self, AgentWorkers};
use crate::map_content::wind::MapWind;
use crate::props::animation::{Bounds, PaletteRows, clip_sound_windows, step_ticks};
use crate::weather::wind::{ClientWind, SharedWind};

/// Whether `model` poses the same at every sequence tick: no skeleton, or
/// every transform's position, rotation and scale track holds at most one
/// key. `pose::bracket` samples a one-key track at that key with weight 0
/// whatever the tick, so the samples, and the pose under a fixed placement,
/// are bit-identical frame to frame (the rain and splash emitters at Gadd's).
fn pose_is_static(model: &AgentModel) -> bool {
    const ONE_KEY: u16 = 1;
    model.skeleton().is_none_or(|skeleton| {
        skeleton.transforms().iter().all(|transform| {
            transform.position().len() <= ONE_KEY
                && transform.rotation().len() <= ONE_KEY
                && transform.scale().len() <= ONE_KEY
        })
    })
}

/// The raindrop's and the snowflake's texture files
/// (GWToolbox++ `WeatherModule.cpp`).
pub const RAINDROP_TEXTURE: u32 = 0x1_997d;
/// See [`RAINDROP_TEXTURE`].
pub const SNOWFLAKE_TEXTURE: u32 = 0xca1a;

/// Whether `model` is a map's own rain or snow: one of its clouds draws the
/// raindrop or the snowflake. All of such a model's clouds are its weather
/// (its drops' splashes too).
fn falls_as_weather(model: &AgentModel) -> bool {
    model
        .clouds()
        .iter()
        .any(|cloud| cloud.names(&[RAINDROP_TEXTURE, SNOWFLAKE_TEXTURE]))
}

/// One instance's pose at a tick: its action points as emitter frames, what
/// its clouds ride in and, when they emit from model vertices, its palettes.
#[derive(Debug, Clone)]
struct InstancePose {
    points: Vec<EmitterTransform>,
    /// Of a model whose clouds ride in a slot
    /// ([`AgentModel::clouds_ride`]).
    frames: Option<CloudFrames>,
    palettes: Option<Vec<Vec<PaletteRows>>>,
}

impl InstancePose {
    /// `model`'s pose at `tick` (`None`: no sequence) under `root`; `ride`:
    /// its clouds do.
    fn at(model: &AgentModel, tick: Option<i32>, root: PoseMatrix, ride: bool) -> Self {
        let at = tick.unwrap_or(i32::MIN);
        let (points, frames) = if ride {
            model.points_and_cloud_frames_at(at, root)
        } else {
            (model.action_point_frames_at(at, root), None)
        };
        Self {
            points,
            frames,
            palettes: CloudSims::uses_model_vertices(model.clouds())
                .then(|| model.palettes_at_root(tick, root)),
        }
    }
}

/// Each of `ids` loaded for its effects ([`AgentModel::load_prop_effects`]:
/// the clouds', lightning's and cloth's textures only), in order, on up to one thread
/// per core; `None` for one that will not load or has no clouds, lightning
/// or cloth.
fn load_effect_models(source: &dyn AssetSource, ids: &[u32]) -> Vec<Option<AgentModel>> {
    let load = |model_id: u32| {
        AgentModel::load_prop_effects(source, model_id)
            .inspect_err(|error| {
                tracing::warn!(model_id, %error, "prop effects skipped");
            })
            .ok()
            .filter(|m| {
                !m.clouds().is_empty()
                    || !m.lightnings().is_empty()
                    || !m.cloths().is_empty()
                    || m.has_placed_sounds()
            })
    };
    let threads = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let per_thread = ids.len().div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        let workers: Vec<_> = ids
            .chunks(per_thread)
            .map(|run| scope.spawn(move || run.iter().map(|&id| load(id)).collect::<Vec<_>>()))
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    })
}

/// One placed prop whose model has effects: model id, prop index, placement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedEffect {
    /// The model's `.dat` file id.
    pub model_id: u32,
    /// The prop's index in the map's prop array (its jitter phase).
    pub prop_index: usize,
    /// `props::animation::instance_root` of the prop.
    pub root: PoseMatrix,
    /// The 2-D distance from the eye past which the instance does not exist
    /// (a scattered prop's mip keep radius); `None` for a placed prop.
    pub keep: Option<f32>,
    /// A scattered prop's own mip chunk, `[x0, y0, x1, y1]`
    /// (`map_content::foliage::chunk_of`): it runs only while that chunk is in view
    /// (module docs); `None` for a placed prop, which always runs.
    pub chunk: Option<[f32; 4]>,
}

/// Every effect-carrying prop of one map.
#[derive(Debug, Clone, Default)]
pub struct PropEffects {
    models: Vec<Arc<AgentModel>>,
    /// Per model, [`pose_is_static`].
    static_pose: Vec<bool>,
    /// Per model, [`AgentModel::clouds_ride`].
    clouds_ride: Vec<bool>,
    /// Per model, [`falls_as_weather`].
    map_weather: Vec<bool>,
    /// The map's own rain and snow are stopped
    /// ([`PropEffects::set_map_weather_hidden`]).
    map_weather_hidden: bool,
    instances: Vec<EffectInstance>,
    frame: u64,
    wind: MapWind,
    /// The shared wind: this frame's, `None`
    /// while the weather shows nothing (the cloth takes the map's own).
    shared: Option<SharedWind>,
    /// The cloth force the shared wind gave at the last advance; `None`
    /// while there is none.
    shared_force: Option<[f32; 3]>,
    /// The eye the keep radii are measured from ([`PropEffects::set_eye`]).
    eye: Option<[f32; 3]>,
    /// The map's section-4 tags, tag -> map prop index (the
    /// first record keeps a tag), for the server's `270`s
    /// ([`PropEffects::set_animation`]).
    tags: std::collections::BTreeMap<u16, usize>,
    /// (OURS, the explorer): the kinds switched off for every
    /// prop ([`PropEffects::set_kind`]), bit [`EffectKind::bit`].
    off: u8,
    /// Every instance steps by the frame's own `dt`, unjittered
    /// ([`PropEffects::with_steady_clock`]); `false` is a map's props.
    steady: bool,
}

/// An [`EffectEntry`]'s `why_not` while its kind is off viewer-wide
/// ([`PropEffects::set_kind`]).
pub const OFF_FOR_EVERY_PROP: &str = "switched off for every prop";

/// A kind of prop effect the explorer lists and switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EffectKind {
    /// The model's particle clouds (emitters).
    Particles,
    /// The model's lightning bolts.
    Bolts,
    /// The model's placed sounds
    /// ([`PropEffects::take_sounds`]).
    Sounds,
    /// The model's cloth pieces. Off, a piece is not simulated and draws its
    /// rest mesh on the posed skeleton (`geometry::cloth_part::rest_palette`);
    /// it never goes missing (**OURS**, the explorer's switch).
    Cloth,
}

impl EffectKind {
    /// Its switch bit.
    #[must_use]
    pub const fn bit(self) -> u8 {
        match self {
            Self::Particles => 1,
            Self::Bolts => 2,
            Self::Sounds => 4,
            Self::Cloth => 8,
        }
    }
}

/// One play of a map prop's placed sound, started as the prop's sequence clock
/// crossed its time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PropSound {
    /// The prop's index in the map's prop array.
    pub prop_index: usize,
    /// The `.dat` file.
    pub file: u32,
    /// The record's position under the prop's placement (game world).
    pub position: [f32; 3],
    /// The sound record's parameter.
    pub param: f32,
    /// The play's flags: `crate::agent_model::MODEL_SOUND_FLAGS` for a
    /// sequence's sound, [`AMBIENT_SOUND_FLAGS`] for an ambient one.
    pub flags: u32,
}

pub use crate::agent_model::AMBIENT_SOUND_FLAGS;

/// One effect of a placed prop as the explorer lists it
/// ([`PropEffects::effects_of_prop`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectEntry {
    /// Its kind.
    pub kind: EffectKind,
    /// Its index in the model's list of that kind.
    pub index: usize,
    /// The instance placing it ([`PropEffects::instances_of_prop`] order).
    pub instance: usize,
    /// Live sprites (a particle cloud) or triangles (a bolt) this frame.
    pub live: usize,
    /// Drawn this frame.
    pub active: bool,
    /// Why it is not drawn, when it is not.
    pub why_not: Option<&'static str>,
    /// Its own switch ([`PropEffects::set_prop_effect_item`]).
    pub item_on: bool,
}

#[derive(Debug, Clone)]
#[allow(clippy::struct_excessive_bools, reason = "independent marks")]
struct EffectInstance {
    model: usize,
    /// [`PlacedEffect::model_id`].
    model_id: u32,
    prop_index: usize,
    root: PoseMatrix,
    playback: Option<SequencePlayback>,
    /// The playback's flags (a `270`'s, else the prop default).
    flags: u32,
    clouds: CloudSims,
    bolts: Vec<LightningSim>,
    rng: MsvcRand,
    cloths: Vec<ClothSim>,
    /// [`PlacedEffect::keep`].
    keep: Option<f32>,
    /// Inside its keep radius last frame (always, without one).
    live: bool,
    /// [`PlacedEffect::chunk`].
    chunk: Option<[f32; 4]>,
    /// A scattered emitter's [`CloudSims::cloud_bounds`] per cloud, as of its
    /// last step: a paused one's particles stay where they are.
    boxes: Vec<Option<Bounds>>,
    /// Advanced and drawn this frame: live and in view.
    shown: bool,
    /// Its pose from the first advance, kept while its model's pose is
    /// static ([`pose_is_static`]); `None` before, and always for a moving
    /// one.
    pose: Option<InstancePose>,
    /// The kinds switched off for this instance's prop
    /// ([`PropEffects::set_prop_effect`]).
    off: u8,
    /// Single clouds and bolts switched off (bit = the
    /// item's index; items past 63 cannot be switched)
    /// ([`PropEffects::set_prop_effect_item`]).
    clouds_off: u64,
    bolts_off: u64,
    /// The playing sequence's index (`playback`'s).
    sequence: u32,
    /// The last advance's new-sound windows,
    /// `(sequence, from, to)` ([`clip_sound_windows`]).
    sound_windows: Vec<(u32, i32, i32)>,
    /// Its ambient sounds were handed out ([`PropEffects::take_sounds`]).
    ambient_started: bool,
    /// How many times its cloth was stepped.
    cloth_steps: u64,
    /// The inputs of the cloth pose last handed out by
    /// [`PropEffects::changed_cloth_poses`] (steps, tick, still); `None`
    /// before, or after [`PropEffects::invalidate_cloth_poses`].
    cloth_fed: Option<(u64, Option<i32>, bool)>,
    /// Its clouds are held empty
    /// ([`PropEffects::set_map_weather_hidden`]).
    held_dry: bool,
}

/// Whether item `index` is on under a per-item mask `off`.
fn item_on(off: u64, index: usize) -> bool {
    u32::try_from(index)
        .ok()
        .and_then(|i| 1_u64.checked_shl(i))
        .is_none_or(|bit| off & bit == 0)
}

impl EffectInstance {
    /// Whether the instance is in `view`: always without a chunk or a view;
    /// else its chunk or its live particles' box meets it (module docs).
    fn in_view(&self, view: Option<&Footprint>) -> bool {
        let (Some(chunk), Some(view)) = (self.chunk, view) else {
            return true;
        };
        view.meets(chunk)
            || self
                .boxes
                .iter()
                .flatten()
                .copied()
                .reduce(union)
                .is_some_and(|(lo, hi)| view.meets([lo[0], lo[1], hi[0], hi[1]]))
    }

    /// Its clouds emptied, and held empty when `dry`.
    fn hold_dry(&mut self, model: &AgentModel, dry: bool) {
        let seed = u32::try_from(self.prop_index).unwrap_or(u32::MAX);
        self.clouds = CloudSims::new(model.clouds(), seed);
        if dry {
            let emitters = model.clouds().iter().map(ModelCloud::emitter_count).sum();
            self.clouds.set_muted(&vec![true; emitters]);
        }
        self.boxes.clear();
        self.held_dry = dry;
    }

    /// Keeps the boxes [`Self::in_view`] and the feed ask for, after a step
    /// of its `clouds`.
    fn keep_boxes(&mut self, clouds: &[ModelCloud]) {
        self.boxes.clear();
        if self.chunk.is_some() {
            let sims = &self.clouds;
            self.boxes
                .extend((0..clouds.len()).map(|index| sims.cloud_bounds(clouds, index)));
        }
    }

    /// Whether the instance exists for an eye at `eye` (2-D, its keep).
    fn kept(&self, eye: Option<[f32; 3]>) -> bool {
        let (Some(keep), Some(eye)) = (self.keep, eye) else {
            return true;
        };
        let [r0, r1, _] = self.root.rows;
        let (dx, dy) = (r0[3] - eye[0], r1[3] - eye[1]);
        // Squared: no `hypot` per instance per frame (a negative keep holds none).
        keep >= 0.0 && dx * dx + dy * dy < keep * keep
    }
}

/// One instance's cloth pieces this frame: palettes in the model's cloth
/// order ([`AgentModel::cloths`]) and their world box.
#[derive(Debug, Clone)]
pub struct ClothPose {
    /// The instance, `0..`[`PropEffects::instance_count`].
    pub instance: usize,
    /// The model ([`PropEffects::model`]).
    pub model: usize,
    /// One palette per cloth piece.
    pub palettes: Vec<Vec<PaletteRows>>,
    /// The model's rest box under the placement, grown.
    pub bounds: Bounds,
}

/// One drawn effect item ([`PropEffects::for_each_item`]).
pub enum EffectItem<'a> {
    /// A cloud's sprites ([`EffectDraw::clouds`]).
    Cloud {
        /// The instance that emits it, the same in every frame.
        instance: usize,
        /// The model ([`PropEffects::model`]).
        model: usize,
        /// The model cloud's index.
        cloud: usize,
        /// The map scatters it: it has a keep radius ([`PlacedEffect::keep`]).
        scattered: bool,
        /// How far around their places its particles reach
        /// ([`CloudSims::reach`]).
        reach: f32,
        /// A box that holds all it draws; `None`: not known (a placed prop's).
        bounds: Option<Bounds>,
        /// Its particles, drawn.
        sprites: CloudSprites<'a>,
    },
    /// A lightning's ribbons ([`EffectDraw::bolts`]).
    Bolts {
        /// The model ([`PropEffects::model`]).
        model: usize,
        /// The lightning's index.
        lightning: usize,
        /// Its ribbon vertices.
        triangles: &'a [BoltVertex],
    },
}

impl std::fmt::Debug for EffectItem<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cloud { model, cloud, .. } => f
                .debug_struct("Cloud")
                .field("model", model)
                .field("cloud", cloud)
                .finish_non_exhaustive(),
            Self::Bolts {
                model,
                lightning,
                triangles,
            } => f
                .debug_struct("Bolts")
                .field("model", model)
                .field("lightning", lightning)
                .field("triangles", &triangles.len())
                .finish(),
        }
    }
}

/// One instance's draws this frame.
#[derive(Debug, Clone)]
pub struct EffectDraw {
    /// The model ([`PropEffects::model`]).
    pub model: usize,
    /// The prop's index in the map's prop array ([`PlacedEffect::prop_index`]).
    pub prop_index: usize,
    /// Its clouds' sprites.
    pub clouds: Vec<CloudDraw>,
    /// Its lightnings' ribbons, by lightning index.
    pub bolts: Vec<(usize, Vec<BoltVertex>)>,
}

impl PropEffects {
    /// Loads each distinct model of `placed` for its effects
    /// ([`AgentModel::load_prop_effects`]) and makes one instance per
    /// placement; a model that will not load, or has no clouds, lightning or
    /// cloth, places nothing. `wind` is the map's.
    pub fn load(source: &dyn AssetSource, placed: &[PlacedEffect], wind: MapWind) -> Self {
        let mut out = Self {
            wind,
            ..Self::default()
        };
        // The distinct models in first-placed order, loaded side by side, then
        // numbered in that order.
        let mut distinct: Vec<u32> = Vec::new();
        for place in placed {
            if !distinct.contains(&place.model_id) {
                distinct.push(place.model_id);
            }
        }
        let loaded = load_effect_models(source, &distinct);
        let mut by_id: std::collections::BTreeMap<u32, Option<usize>> =
            std::collections::BTreeMap::new();
        for (model_id, model) in distinct.into_iter().zip(loaded) {
            if let Some(model) = &model {
                tracing::debug!(
                    model_id,
                    clouds = model.clouds().len(),
                    lightnings = model.lightnings().len(),
                    cloths = model.cloths().len(),
                    "prop effect model"
                );
            }
            let index = model.map(|model| {
                out.static_pose.push(pose_is_static(&model));
                out.clouds_ride.push(model.clouds_ride());
                out.map_weather.push(falls_as_weather(&model));
                out.models.push(Arc::new(model));
                out.models.len().saturating_sub(1)
            });
            by_id.insert(model_id, index);
        }
        for place in placed {
            let Some(&Some(index)) = by_id.get(&place.model_id) else {
                continue;
            };
            let Some(held) = out.models.get(index) else {
                continue;
            };
            let seed = u32::try_from(place.prop_index).unwrap_or(u32::MAX);
            let playback = held
                .skeleton()
                .and_then(|skeleton| SequencePlayback::default_for_prop(&skeleton));
            let [r0, r1, r2] = place.root.rows;
            tracing::debug!(
                model_id = place.model_id,
                prop_index = place.prop_index,
                position = ?[r0[3], r1[3], r2[3]],
                "prop effect placed"
            );
            out.instances.push(EffectInstance {
                model: index,
                model_id: place.model_id,
                prop_index: place.prop_index,
                root: place.root,
                playback,
                flags: PROP_DEFAULT_FLAGS,
                clouds: CloudSims::new(held.clouds(), seed),
                bolts: held.lightnings().iter().map(LightningSim::new).collect(),
                rng: MsvcRand::new(seed.wrapping_add(1)),
                cloths: held
                    .cloths()
                    .iter()
                    .map(|(_, record)| ClothSim::new(record))
                    .collect(),
                keep: place.keep,
                live: place.keep.is_none(),
                chunk: place.chunk,
                boxes: Vec::new(),
                shown: place.keep.is_none(),
                pose: None,
                off: 0,
                clouds_off: 0,
                bolts_off: 0,
                sequence: eden_assets::model::PROP_DEFAULT_SEQUENCE,
                sound_windows: Vec::new(),
                ambient_started: false,
                cloth_steps: 0,
                cloth_fed: None,
                held_dry: false,
            });
        }
        out
    }

    /// Placed instances.
    #[must_use]
    pub fn instance_count(&self) -> usize {
        self.instances.len()
    }

    /// The model's `.dat` file id and the prop's index of `instance`
    /// ([`EffectItem::Cloud`]), and whether the map scatters it.
    #[must_use]
    pub fn placed_as(&self, instance: usize) -> Option<(u32, usize, bool)> {
        let placed = self.instances.get(instance)?;
        Some((placed.model_id, placed.prop_index, placed.keep.is_some()))
    }

    /// The instances drawn for map prop `prop_index`, with their model
    /// ([`PropEffects::model`]): whose cloth a prop's `271` colour reaches.
    pub fn instances_of_prop(
        &self,
        prop_index: usize,
    ) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.instances
            .iter()
            .enumerate()
            .filter(move |(_, instance)| instance.prop_index == prop_index)
            .map(|(at, instance)| (at, instance.model))
    }

    /// A position set on a live instance: every instance of map prop
    /// `prop_index` is placed under `root` from now on (its emitters spawn
    /// there; particles already out go with their slot, or keep their places in
    /// world space). Its kept static pose is dropped so the next advance poses
    /// it there. Returns how many instances moved.
    pub fn set_root(&mut self, prop_index: usize, root: PoseMatrix) -> usize {
        let mut moved = 0_usize;
        for instance in self
            .instances
            .iter_mut()
            .filter(|instance| instance.prop_index == prop_index)
        {
            instance.root = root;
            instance.pose = None;
            moved = moved.saturating_add(1);
        }
        moved
    }

    /// The map's section-4 tags, `(tag, map prop index)` in
    /// file order; the first record keeps a tag.
    pub(crate) fn set_tags(&mut self, tags: &[(u16, usize)]) {
        for &(tag, prop) in tags {
            self.tags.entry(tag).or_insert(prop);
        }
    }

    /// `270 PropAnimation` on the effects of prop `tag`: each
    /// of its instances plays the linked `sequence` under `flags`
    /// (as `PropAnimation::set_animation` poses the prop), so its emitters'
    /// and bolts' visibility tracks read the server's sequence rather than the
    /// prop's first. Returns whether an instance took it.
    pub fn set_animation(&mut self, tag: u16, sequence: u32, flags: u32) -> bool {
        let Some(&prop) = self.tags.get(&tag) else {
            return false;
        };
        let mut set = false;
        for instance in self.instances.iter_mut().filter(|i| i.prop_index == prop) {
            let Some(skeleton) = self.models.get(instance.model).and_then(|m| m.skeleton()) else {
                continue;
            };
            let ids: Vec<u32> = (0..skeleton.sequence_count())
                .filter_map(|i| skeleton.sequence(i).map(eden_assets::model::Sequence::id))
                .collect();
            let Some((index, play)) = crate::agent_model::link::link_sequence(&ids, Some(sequence))
                .and_then(|i| u32::try_from(i).ok())
                .and_then(|i| {
                    let s = skeleton.sequence(i)?;
                    let play =
                        SequencePlayback::start(s, flags).or_else(|| SequencePlayback::hold(s))?;
                    Some((i, play))
                })
            else {
                continue;
            };
            instance.sequence = index;
            instance.playback = Some(play);
            instance.flags = flags;
            instance.pose = None;
            set = true;
        }
        set
    }

    /// The eye the keep radii are measured from, for the next
    /// [`PropEffects::advance`] and [`PropEffects::draws`].
    pub const fn set_eye(&mut self, eye: [f32; 3]) {
        self.eye = Some(eye);
    }

    /// Appends `other`'s models and instances (a map's scattered emitters,
    /// loaded after its placed props). The wind stays this one's.
    pub fn extend(&mut self, other: Self) {
        let base = self.models.len();
        self.models.extend(other.models);
        self.static_pose.extend(other.static_pose);
        self.clouds_ride.extend(other.clouds_ride);
        self.map_weather.extend(other.map_weather);
        self.instances
            .extend(other.instances.into_iter().map(|instance| EffectInstance {
                model: instance.model.saturating_add(base),
                ..instance
            }));
    }

    /// Whether anything here changes per frame: effect instances, or the
    /// map's wind (which the agents' cloth reads too).
    #[must_use]
    pub fn animates(&self) -> bool {
        !self.instances.is_empty() || self.wind.blows()
    }

    /// The cloth's wind force as last advanced: the shared wind's while
    /// the weather shows one, else the map's own.
    #[must_use]
    pub fn wind_force(&self) -> [f32; 3] {
        self.shared_force.unwrap_or_else(|| self.wind.force())
    }

    /// Shared wind: the next advances' wind (`None`: the map's own,
    /// unchanged). The map's own clock advances either way, so it resumes
    /// where it would have been.
    pub const fn set_shared_wind(&mut self, wind: Option<SharedWind>) {
        self.shared = wind;
    }

    /// The map's own rain and snow ([`falls_as_weather`]'s models) stop
    /// (`true`) from the next advance on: their living particles go and
    /// nothing spawns; `false`: they start again, from none. Every other
    /// model runs as ever.
    ///
    /// Source: GWToolbox++ `WeatherModule.cpp` (`HideGameWeather`).
    pub const fn set_map_weather_hidden(&mut self, hidden: bool) {
        self.map_weather_hidden = hidden;
    }

    /// The map's own wind record, what the shared wind starts from.
    #[must_use]
    pub fn client_wind(&self) -> ClientWind {
        ClientWind::of(&self.wind)
    }

    /// The map's unit wind direction as last advanced (the cloud sheet's
    /// scroll, `crate::map_content::sky::SkyScroll`).
    #[must_use]
    pub fn wind_direction(&self) -> [f32; 3] {
        self.wind.direction()
    }

    /// Every instance with cloth: its pieces' palettes this frame
    /// (`ClothSim::part_palette` over the posed part).
    #[must_use]
    pub fn cloth_poses(&self) -> Vec<ClothPose> {
        self.instances
            .iter()
            .enumerate()
            .filter_map(|(at, instance)| self.cloth_pose(at, instance))
            .collect()
    }

    /// [`PropEffects::cloth_poses`] for the instances whose
    /// pose may differ from the one this handed out last: its cloth stepped,
    /// its sequence tick moved, or its cloth was switched on or off. An
    /// instance out of view does not advance, so its last pose stands
    /// (the scene keeps it); the pose is a pure function of those inputs.
    pub fn changed_cloth_poses(&mut self) -> Vec<ClothPose> {
        let global_off = self.off;
        let changed: Vec<usize> = self
            .instances
            .iter_mut()
            .enumerate()
            .filter(|(_, instance)| !instance.cloths.is_empty())
            .filter_map(|(at, instance)| {
                let still = (global_off | instance.off) & EffectKind::Cloth.bit() != 0;
                let key = (
                    instance.cloth_steps,
                    instance.playback.map(|play| play.tick()),
                    still,
                );
                (instance.cloth_fed.replace(key) != Some(key)).then_some(at)
            })
            .collect();
        changed
            .into_iter()
            .filter_map(|at| self.cloth_pose(at, self.instances.get(at)?))
            .collect()
    }

    /// The next [`PropEffects::changed_cloth_poses`] hands out
    /// every cloth pose (the scene's cloth parts were made again).
    pub fn invalidate_cloth_poses(&mut self) {
        for instance in &mut self.instances {
            instance.cloth_fed = None;
        }
    }

    /// Instance `at`'s cloth pose, `None` without cloth.
    fn cloth_pose(&self, at: usize, instance: &EffectInstance) -> Option<ClothPose> {
        if instance.cloths.is_empty() {
            return None;
        }
        let model = self.models.get(instance.model)?;
        let tick = instance.playback.map(|play| play.tick());
        let posed = model.palettes_at_root(tick, instance.root);
        // Switched off, the rest mesh.
        let still = (self.off | instance.off) & EffectKind::Cloth.bit() != 0;
        let palettes = model
            .cloths()
            .iter()
            .zip(&instance.cloths)
            .map(|((part, record), sim)| {
                posed.get(*part).map_or_default(|palette| {
                    if still {
                        crate::geometry::cloth_part::rest_palette(record, palette)
                    } else {
                        sim.part_palette(record, palette)
                    }
                })
            })
            .collect();
        Some(ClothPose {
            instance: at,
            model: instance.model,
            palettes,
            bounds: model.world_bounds_at(instance.root),
        })
    }

    /// Whether no prop carries effects.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.instances.is_empty()
    }

    /// Model `index`.
    #[must_use]
    pub fn model(&self, index: usize) -> Option<&AgentModel> {
        self.models.get(index).map(AsRef::as_ref)
    }

    /// Each instance's model and world position.
    pub fn placements(&self) -> impl Iterator<Item = (usize, [f32; 3])> + '_ {
        self.instances.iter().map(|instance| {
            let [r0, r1, r2] = instance.root.rows;
            (instance.model, [r0[3], r1[3], r2[3]])
        })
    }

    /// The map props with particle clouds or bolts, live or not.
    pub fn burning_props(&self) -> impl Iterator<Item = usize> + '_ {
        self.instances
            .iter()
            .filter(|instance| {
                self.models.get(instance.model).is_some_and(|model| {
                    !model.clouds().is_empty() || !model.lightnings().is_empty()
                })
            })
            .map(|instance| instance.prop_index)
    }

    /// The loaded models.
    pub fn models(&self) -> impl Iterator<Item = &AgentModel> {
        self.models.iter().map(AsRef::as_ref)
    }

    /// Advances `seconds` in 60 Hz frames (the headless shot's clock).
    pub fn prime(&mut self, seconds: f32) {
        self.prime_in(seconds, None);
    }

    /// [`PropEffects::prime`] with a scattered emitter out of `view` paused
    /// ([`PropEffects::advance_in`]); every map prop advances, as the
    /// prop clock's prime poses every prop.
    pub fn prime_in(&mut self, seconds: f32, view: Option<&Footprint>) {
        self.prime_in_on(seconds, view, None);
    }

    /// [`PropEffects::prime_in`] stepping on `workers`
    /// ([`PropEffects::advance_in_on`]).
    pub fn prime_in_on(
        &mut self,
        seconds: f32,
        view: Option<&Footprint>,
        workers: Option<&dyn AgentWorkers>,
    ) {
        for dt in super::animation::prime_steps(seconds) {
            self.advance_in_on(dt, view, &|_| true, workers);
        }
    }

    /// These effects belong to models the caller animates itself (the pregame
    /// scene's), so every instance steps by the frame's own `dt`, `dt * 100000`
    /// ticks with no jitter. Only the map props' step is jittered.
    #[must_use]
    pub fn with_steady_clock(mut self) -> Self {
        self.steady = true;
        self
    }

    /// Instance `prop_index`'s tick step on frame `frame`: the map props'
    /// jittered step, or the plain one ([`PropEffects::with_steady_clock`]);
    /// [`PropEffects::advance_in`] makes the same `step_ticks` call.
    #[cfg(test)]
    pub(crate) fn ticks(&self, dt: f32, frame: u64, prop_index: usize) -> i32 {
        step_ticks(self.steady, dt, frame, prop_index)
    }

    /// One frame of `dt` seconds with every instance in view and kept
    /// ([`PropEffects::advance_in`]).
    pub fn advance(&mut self, dt: f32) {
        self.advance_in(dt, None, &|_| true);
    }

    /// One frame of `dt` seconds: each instance's jittered tick step
    /// advances its sequence, its visibility tracks, clouds and lightning;
    /// a scattered emitter out of `view` pauses (module docs; `None`: all
    /// in view), and so does a map prop for which `kept(its prop index)` is
    /// false (out of the working set).
    pub fn advance_in(&mut self, dt: f32, view: Option<&Footprint>, kept: &dyn Fn(usize) -> bool) {
        self.advance_in_on(dt, view, kept, None);
    }

    /// [`PropEffects::advance_in`] with each shown instance's pose, clouds,
    /// lightning and cloth stepped on `workers`. An
    /// instance's step touches its own state only (its own `MsvcRand`, sims
    /// and pose), so the result does not depend on the threads.
    pub fn advance_in_on(
        &mut self,
        dt: f32,
        view: Option<&Footprint>,
        kept: &dyn Fn(usize) -> bool,
        workers: Option<&dyn AgentWorkers>,
    ) {
        let frame = self.frame;
        self.frame = self.frame.wrapping_add(1);
        let steady = self.steady;
        let client = self.wind.advance(dt);
        // Shared wind: one force for every cloth, the front taken at the
        // eye; none → the map's own, untouched.
        let at = self.eye.map_or([0.0; 2], |[x, y, _]| [x, y]);
        self.shared_force = self.shared.map(|w| w.cloth_force(client, at));
        let wind = self.shared_force.unwrap_or(client);
        let eye = self.eye;
        // The serial part: keep, view, the sequence clock and its sound
        // windows; each shown instance's step is then its own.
        let mut steps: Vec<Option<(f32, Option<i32>)>> = Vec::with_capacity(self.instances.len());
        let mut used = vec![false; self.models.len()];
        for instance in &mut self.instances {
            steps.push(None);
            instance.sound_windows.clear();
            let Some(model) = self.models.get(instance.model) else {
                continue;
            };
            if !instance.kept(eye) {
                if instance.live {
                    // Out of its keep radius: the instance goes.
                    let seed = u32::try_from(instance.prop_index).unwrap_or(u32::MAX);
                    instance.clouds = CloudSims::new(model.clouds(), seed);
                    instance.held_dry = false;
                    instance.boxes.clear();
                    instance.bolts = model.lightnings().iter().map(LightningSim::new).collect();
                    instance.live = false;
                }
                instance.shown = false;
                continue;
            }
            instance.live = true;
            let dry =
                self.map_weather_hidden && self.map_weather.get(instance.model) == Some(&true);
            if instance.held_dry != dry {
                instance.hold_dry(model, dry);
            }
            // Out of view, or a map prop out of the working set: skipped,
            // particles kept.
            instance.shown =
                instance.in_view(view) && (instance.chunk.is_some() || kept(instance.prop_index));
            if !instance.shown {
                continue;
            }
            let ticks = step_ticks(steady, dt, frame, instance.prop_index);
            if let Some(play) = instance.playback.as_mut() {
                let before = *play;
                play.advance(ticks, instance.flags);
                // The sequence's sound windows.
                if let Some(skeleton) = model.skeleton() {
                    let clip = |play| Clip {
                        sequence: instance.sequence,
                        flags: instance.flags,
                        play,
                    };
                    instance.sound_windows =
                        clip_sound_windows(&skeleton, clip(before), clip(*play));
                }
            }
            #[expect(clippy::cast_precision_loss, reason = "a frame's ticks")]
            let seconds = ticks as f32 * TICK_SECONDS;
            if let Some(slot) = steps.last_mut() {
                *slot = Some((seconds, instance.playback.map(|play| play.tick())));
            }
            if let Some(flag) = used.get_mut(instance.model) {
                *flag = true;
            }
        }
        // Each shown model's visibility tracks, parsed once a frame.
        let models = &self.models;
        let model_tracks: Vec<Option<VisTracks<'_>>> = models
            .iter()
            .zip(&used)
            .map(|(model, &used)| used.then(|| model.vis_tracks()).flatten())
            .collect();
        let (static_pose, clouds_ride) = (&self.static_pose, &self.clouds_ride);
        let cloth_off = self.off & EffectKind::Cloth.bit();
        let shown: Vec<(&mut EffectInstance, (f32, Option<i32>))> = self
            .instances
            .iter_mut()
            .zip(steps)
            .filter_map(|(instance, step)| step.map(|step| (instance, step)))
            .collect();
        workers::for_each_mut_on(workers, shown, |(instance, (seconds, tick))| {
            let Some(model) = models.get(instance.model) else {
                return;
            };
            step_instance(
                model,
                instance,
                (*seconds, *tick),
                StepShared {
                    is_static: static_pose.get(instance.model).copied().unwrap_or(false),
                    ride: clouds_ride.get(instance.model).copied().unwrap_or(false),
                    tracks: model_tracks.get(instance.model).and_then(Option::as_ref),
                    cloth_off,
                    wind,
                },
            );
        });
    }

    /// Every instance's sprites and ribbons this frame, the ribbons facing
    /// `eye`; instances drawing nothing, and those out of their keep radius
    /// or out of view at the last advance, are left out; so is a kind
    /// switched off ([`PropEffects::set_kind`], [`PropEffects::set_prop_effect`]).
    #[must_use]
    pub fn draws(&self, eye: [f32; 3]) -> Vec<EffectDraw> {
        self.draws_listed(eye)
    }

    /// [`PropEffects::draws`] without its lists (the props' feed):
    /// per shown instance in order, `visit` each drawn cloud's sprites (cloud
    /// order), then each drawn lightning's ribbons (lightning order) —
    /// exactly the items, and in the order, [`PropEffects::draws`] lists.
    pub fn for_each_item(&self, eye: [f32; 3], visit: &mut dyn FnMut(EffectItem<'_>)) {
        let shown = self.instances.iter().enumerate();
        for (number, instance) in shown.filter(|(_, instance)| instance.shown) {
            let Some(model) = self.models.get(instance.model) else {
                continue;
            };
            let off = self.off | instance.off;
            if off & EffectKind::Particles.bit() == 0 {
                instance
                    .clouds
                    .for_each_draw(model.clouds(), &mut |cloud, sprites| {
                        if item_on(instance.clouds_off, cloud) {
                            let reach = instance.clouds.reach(model.clouds(), cloud);
                            let held = instance.boxes.get(cloud).copied().flatten();
                            visit(EffectItem::Cloud {
                                instance: number,
                                model: instance.model,
                                cloud,
                                scattered: instance.keep.is_some(),
                                reach,
                                bounds: held.map(|(low, high)| {
                                    (low.map(|v| v - reach), high.map(|v| v + reach))
                                }),
                                sprites,
                            });
                        }
                    });
            }
            if off & EffectKind::Bolts.bit() == 0 {
                for (index, (bolts, sim)) in
                    model.lightnings().iter().zip(&instance.bolts).enumerate()
                {
                    if !item_on(instance.bolts_off, index) {
                        continue;
                    }
                    let triangles = sim.triangles(bolts, eye);
                    if !triangles.is_empty() {
                        visit(EffectItem::Bolts {
                            model: instance.model,
                            lightning: index,
                            triangles: &triangles,
                        });
                    }
                }
            }
        }
    }

    /// [`PropEffects::draws`]' lists.
    fn draws_listed(&self, eye: [f32; 3]) -> Vec<EffectDraw> {
        self.instances
            .iter()
            .filter(|instance| instance.shown)
            .filter_map(|instance| {
                let model = self.models.get(instance.model)?;
                let off = self.off | instance.off;
                let clouds = if off & EffectKind::Particles.bit() == 0 {
                    let mut clouds = instance.clouds.draws(model.clouds());
                    clouds.retain(|draw| item_on(instance.clouds_off, draw.cloud));
                    clouds
                } else {
                    Vec::new()
                };
                let bolts: Vec<_> = if off & EffectKind::Bolts.bit() == 0 {
                    model
                        .lightnings()
                        .iter()
                        .zip(&instance.bolts)
                        .enumerate()
                        .filter(|(index, _)| item_on(instance.bolts_off, *index))
                        .map(|(index, (bolts, sim))| (index, sim.triangles(bolts, eye)))
                        .filter(|(_, triangles)| !triangles.is_empty())
                        .collect()
                } else {
                    Vec::new()
                };
                (!clouds.is_empty() || !bolts.is_empty()).then_some(EffectDraw {
                    model: instance.model,
                    prop_index: instance.prop_index,
                    clouds,
                    bolts,
                })
            })
            .collect()
    }
}

impl PropEffects {
    /// (OURS, the explorer): kind `kind` drawn for every prop
    /// (`on`, the default) or for none. The simulation runs either way, so
    /// switching back on shows the effect as it stands.
    pub const fn set_kind(&mut self, kind: EffectKind, on: bool) {
        if on {
            self.off &= !kind.bit();
        } else {
            self.off |= kind.bit();
        }
    }

    /// Whether kind `kind` is drawn for every prop ([`PropEffects::set_kind`]).
    #[must_use]
    pub const fn kind_on(&self, kind: EffectKind) -> bool {
        self.off & kind.bit() == 0
    }

    /// (OURS): kind `kind` drawn (`on`) or not for map prop
    /// `prop_index`'s effect instances. Returns how many instances it set.
    pub fn set_prop_effect(&mut self, prop_index: usize, kind: EffectKind, on: bool) -> usize {
        let mut set = 0_usize;
        for instance in self
            .instances
            .iter_mut()
            .filter(|i| i.prop_index == prop_index)
        {
            if on {
                instance.off &= !kind.bit();
            } else {
                instance.off |= kind.bit();
            }
            set = set.saturating_add(1);
        }
        set
    }

    /// (OURS): item `index` of kind `kind` (one cloud, one
    /// bolt) drawn (`on`) or not for map prop `prop_index`. Returns the
    /// instances it set; an index past 63 sets none.
    pub fn set_prop_effect_item(
        &mut self,
        prop_index: usize,
        (kind, index): (EffectKind, usize),
        on: bool,
    ) -> usize {
        let Some(bit) = u32::try_from(index).ok().and_then(|i| 1_u64.checked_shl(i)) else {
            return 0;
        };
        let mut set = 0_usize;
        for instance in self
            .instances
            .iter_mut()
            .filter(|i| i.prop_index == prop_index)
        {
            let mask = match kind {
                EffectKind::Particles => &mut instance.clouds_off,
                EffectKind::Bolts => &mut instance.bolts_off,
                // A prop's sounds, and its cloth, switch as one
                // (`set_prop_effect`).
                EffectKind::Sounds | EffectKind::Cloth => return 0,
            };
            if on {
                *mask &= !bit;
            } else {
                *mask |= bit;
            }
            set = set.saturating_add(1);
        }
        set
    }

    /// The ambient sounds (`AgentModel::ambient_sounds`) of every placed prop
    /// not yet started, each placed under the prop's root, to play looping
    /// ([`AMBIENT_SOUND_FLAGS`]). They start with the prop, in view or not,
    /// and no clock plays them again: each prop's are handed out once. A prop
    /// with its sounds switched off ([`EffectKind::Sounds`], per prop or for
    /// every prop) is as one whose model is gone: its running loops are named
    /// in the second list, to stop, and they start again once it is switched
    /// on. A scattered prop's (one with a keep radius) are never started.
    #[must_use]
    pub fn start_ambient_sounds(&mut self) -> (Vec<PropSound>, Vec<usize>) {
        let mut out = Vec::new();
        let mut stops = Vec::new();
        let global_off = self.off & EffectKind::Sounds.bit() != 0;
        for instance in &mut self.instances {
            let Some(model) = self.models.get(instance.model) else {
                continue;
            };
            let off = global_off || instance.off & EffectKind::Sounds.bit() != 0;
            if off && instance.ambient_started {
                instance.ambient_started = false;
                stops.push(instance.prop_index);
            }
            if off || instance.ambient_started || instance.keep.is_some() {
                continue;
            }
            instance.ambient_started = true;
            for (file, local, param) in model.ambient_sounds() {
                out.push(PropSound {
                    prop_index: instance.prop_index,
                    file,
                    position: instance.root.transform_point(local),
                    param,
                    flags: AMBIENT_SOUND_FLAGS,
                });
            }
        }
        (out, stops)
    }

    /// This frame's placed sounds of every prop, each placed under the prop's
    /// root.
    ///
    /// A prop for which `posed(prop index)` is `true` is posed per frame by
    /// `crate::props::animation`: its sounds come from that clock's windows,
    /// `posed_windows` (`PropAnimation::sound_windows`: the clip it plays,
    /// the offline idle and the explorer's override included; paused while
    /// culled). Any other prop plays its first sequence on this instance's
    /// clock, its sounds started only while `kept(prop index)`: the prop is
    /// in the working set, the only props that animate. Switched-off sounds
    /// ([`EffectKind::Sounds`], per prop or for every prop) start nothing.
    ///
    /// The ambient loops are not among them ([`Self::start_ambient_sounds`]).
    #[must_use]
    pub fn take_sounds(
        &self,
        posed_windows: &[(usize, u32, i32, i32)],
        posed: impl Fn(usize) -> bool,
        kept: impl Fn(usize) -> bool,
    ) -> Vec<PropSound> {
        let mut out = Vec::new();
        let global_off = self.off & EffectKind::Sounds.bit() != 0;
        for instance in &self.instances {
            let Some(model) = self.models.get(instance.model) else {
                continue;
            };
            if global_off || instance.off & EffectKind::Sounds.bit() != 0 || !instance.shown {
                continue;
            }
            // The windows walked in place (no per-instance list).
            let mut emit = |(sequence, from, to): (u32, i32, i32)| {
                for (file, local, param) in model.placed_sounds(sequence, from, to) {
                    out.push(PropSound {
                        prop_index: instance.prop_index,
                        file,
                        position: instance.root.transform_point(local),
                        param,
                        flags: crate::agent_model::MODEL_SOUND_FLAGS,
                    });
                }
            };
            if posed(instance.prop_index) {
                posed_windows
                    .iter()
                    .filter(|w| w.0 == instance.prop_index)
                    .for_each(|&(_, sequence, from, to)| emit((sequence, from, to)));
            } else if kept(instance.prop_index) {
                instance.sound_windows.iter().copied().for_each(&mut emit);
            }
        }
        out
    }

    /// Map prop `prop_index`'s particle clouds and bolts,
    /// each with what it draws this frame (`eye`: the camera, for the bolts'
    /// facing) and why not when it draws nothing.
    #[must_use]
    pub fn effects_of_prop(&self, prop_index: usize, eye: [f32; 3]) -> Vec<EffectEntry> {
        let mut out = Vec::new();
        for (at, instance) in self
            .instances
            .iter()
            .enumerate()
            .filter(|(_, i)| i.prop_index == prop_index)
        {
            let Some(model) = self.models.get(instance.model) else {
                continue;
            };
            let off = self.off | instance.off;
            let why = |kind: EffectKind, live: usize, item: bool| -> Option<&'static str> {
                if !item {
                    Some("this item switched off")
                } else if self.off & kind.bit() != 0 {
                    Some(OFF_FOR_EVERY_PROP)
                } else if off & kind.bit() != 0 {
                    Some("switched off for this prop")
                } else if !instance.live {
                    Some("outside its keep radius")
                } else if !instance.shown {
                    Some("out of view or the working set (its clock pauses)")
                } else if live == 0 {
                    Some("nothing live now (its sequence gate or emission)")
                } else {
                    None
                }
            };
            let sprites = instance.clouds.draws(model.clouds());
            for index in 0..model.clouds().len() {
                let live = sprites
                    .iter()
                    .find(|d| d.cloud == index)
                    .map_or(0, |d| d.sprites.len());
                let item = item_on(instance.clouds_off, index);
                let why_not = why(EffectKind::Particles, live, item);
                out.push(EffectEntry {
                    kind: EffectKind::Particles,
                    index,
                    instance: at,
                    live,
                    active: why_not.is_none(),
                    why_not,
                    item_on: item,
                });
            }
            for (index, (bolt, sim)) in model.lightnings().iter().zip(&instance.bolts).enumerate() {
                let live = sim.triangles(bolt, eye).len();
                let item = item_on(instance.bolts_off, index);
                let why_not = why(EffectKind::Bolts, live, item);
                out.push(EffectEntry {
                    kind: EffectKind::Bolts,
                    index,
                    instance: at,
                    live,
                    active: why_not.is_none(),
                    why_not,
                    item_on: item,
                });
            }
            // One row per cloth piece; `live` is its
            // vertex count, `active` that it is simulated this frame.
            for (index, ((_, record), _)) in model.cloths().iter().zip(&instance.cloths).enumerate()
            {
                let live = record.positions.len();
                let why_not = why(EffectKind::Cloth, live, true);
                out.push(EffectEntry {
                    kind: EffectKind::Cloth,
                    index,
                    instance: at,
                    live,
                    active: why_not.is_none(),
                    why_not,
                    item_on: true,
                });
            }
            // One row for the model's placed sounds;
            // `live` counts those of this instance's sequence (its first, or
            // the server's; a posed prop's offline idle is not counted) and
            // its ambient ones.
            if model.has_placed_sounds() {
                let live = model
                    .placed_sounds(instance.sequence, i32::MIN, i32::MAX)
                    .len()
                    .saturating_add(model.ambient_sounds().len());
                let why_not = why(EffectKind::Sounds, live, true).map(|why| {
                    if live == 0 && instance.shown && why.starts_with("nothing live") {
                        "its sequence places no sound"
                    } else {
                        why
                    }
                });
                out.push(EffectEntry {
                    kind: EffectKind::Sounds,
                    index: 0,
                    instance: at,
                    live,
                    active: why_not.is_none(),
                    why_not,
                    item_on: true,
                });
            }
        }
        out
    }
}

/// Steps `instance`'s cloth pieces under the prop's pose at `tick`, each in the
/// map's wind. What every shown instance's step reads ([`step_instance`]).
#[derive(Clone, Copy)]
struct StepShared<'a> {
    is_static: bool,
    ride: bool,
    tracks: Option<&'a VisTracks<'a>>,
    cloth_off: u8,
    wind: [f32; 3],
}

/// One shown instance's pose, clouds, lightning and cloth for a step of
/// `seconds` at sequence `tick` ([`PropEffects::advance_in_on`]).
fn step_instance(
    model: &AgentModel,
    instance: &mut EffectInstance,
    (seconds, tick): (f32, Option<i32>),
    shared: StepShared<'_>,
) {
    let moving;
    let pose = if shared.is_static {
        instance
            .pose
            .get_or_insert_with(|| InstancePose::at(model, tick, instance.root, shared.ride))
    } else {
        moving = InstancePose::at(model, tick, instance.root, shared.ride);
        &moving
    };
    let vis = shared.tracks.map(|tracks| VisFrame {
        tracks,
        lists: model.cloud_vis(),
        tick: tick.unwrap_or_else(|| model.rest_vis_tick()),
    });
    let vertices = pose
        .palettes
        .as_deref()
        .map(|palettes| PartVertices::new(model, palettes));
    let step = (
        seconds,
        crate::agent_model::emitter_vertices::as_dyn(vertices.as_ref()),
    );
    // In a slot, what is already in the air moves, turns and scales with it.
    if let Some(frames) = &pose.frames {
        instance
            .clouds
            .advance_framed(model.clouds(), vis, step, frames);
    } else {
        instance
            .clouds
            .advance(model.clouds(), vis, step, &pose.points);
    }
    // The lightning's enable masks: a source or target whose action point the
    // visibility tracks turned off spawns nothing.
    let clouds = &instance.clouds;
    for (bolts, sim) in model.lightnings().iter().zip(&mut instance.bolts) {
        sim.advance_gated(bolts, seconds, &pose.points, &mut instance.rng, &|point| {
            clouds.point_enabled(point)
        });
    }
    // A cloth switched off is not stepped.
    if (shared.cloth_off | instance.off) & EffectKind::Cloth.bit() == 0 {
        advance_cloths(model, instance, tick, (seconds, shared.wind));
        instance.cloth_steps = instance.cloth_steps.wrapping_add(1);
    }
    instance.keep_boxes(model.clouds());
}

fn advance_cloths(
    model: &AgentModel,
    instance: &mut EffectInstance,
    tick: Option<i32>,
    step: (f32, [f32; 3]),
) {
    if !crate::agent_model::cloths_due(model, &mut instance.cloths, step) {
        return;
    }
    let posed = model.palettes_at_root(tick, instance.root);
    let ids: Vec<u32> = model
        .cloths()
        .iter()
        .flat_map(|(_, record)| record.obstacles.iter().map(|o| o.bone))
        .collect();
    let bones = if ids.is_empty() {
        Vec::new()
    } else {
        model.bone_matrices_at(tick.unwrap_or(i32::MIN), instance.root, &ids)
    };
    let bone = |id: u32| bones.iter().find(|(b, _)| *b == id).map(|(_, m)| *m);
    for ((part, record), sim) in model.cloths().iter().zip(&mut instance.cloths) {
        if let Some(palette) = posed.get(*part) {
            sim.advance(record, step, palette, &bone);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
