//! One agent model, decoded once and posed per frame.
//!
//! # The two fronts, and what they share
//!
//! | agent | model file(s) | skeleton | texture |
//! |---|---|---|---|
//! | NPC / monster | one `model_file_id` (`NPC_UPDATE_PROPERTIES`, GWCA `NPC::model_file_id`) | in the same file | the model's own base textures (no rect-composite) |
//! | player | appearance word + worn items -> `resolve_dyed` | its own file (composite type 1/2) | composite atlases, base-texture fallback |
//!
//! Both end as parts in **model space** plus the `0x0FA1` bytes and one
//! `GroupTable` per part. Placement and animation happen per frame
//! ([`AgentModel::pose`]); nothing is baked.
//!
//! **Which array a group's transform ids index** follows the two existing call
//! sites and is not decided here (`eden_assets::model::group_palette_with`):
//! the compacted palette for a single-file model (`props::animation`, 197,278 of
//! 197,278 retail ids), the uncompacted array for a composite whose skeleton
//! sets bit 28 on every transform (`geometry::character::compose_palette`).
//!
//! The NPC's model file id comes from `StoC 86`. Source: its name `model_file_id` is GWCA
//! `GameEntities/NPC.h`'s, a label only. The agent basis is `u` = facing, `v` = up
//! `(0,0,-1)`.

use std::sync::Arc;

use eden_assets::animation::constant_anim::ConstantTracks;
use eden_assets::animation::vis::{VisLatch, VisObjectLists, VisTracks};
use eden_assets::composite::WornPiece;
use eden_assets::composite::emblem::GuildTabard;
use eden_assets::model::cloth_record::ClothRecord;
use eden_assets::model::collision::{BoundingCylinder, PICK_CYLINDER};
use eden_assets::model::{GroupTable, MeshDesc, Sequence, Skeleton, SkeletonData};

use super::clouds::ModelCloud;
use super::ground_item::GroundItem;
use super::lightning::ModelLightning;
use super::load_phases::LoadPhases;
use super::sequences::{AgentAnimator, AnimationSet, AnimationTables, DEFAULT_WIELD};
use crate::geometry::{CharacterAtlas, GeometryPart};
use crate::map_content::geometry::PartAlphaTest;
use crate::props::animation::{Bounds, PaletteRows};
use crate::scene::geometry::SceneTexture;

mod assemble;
mod load;
mod parts;
mod points;
mod pose;
mod sounds;
pub(super) use assemble::skeleton_of;
pub(crate) use load::{load_cubes, part_cube_ids};

/// The cape's composite type: the player composite's emblem show's
/// id lookup `(9, race, profession)`.
pub const CAPE_COMPOSITE_TYPE: u32 = 9;

/// The tabard a cape worn as a piece draws (the offline demo's, with no
/// [`super::ModelKey`] cape; Eden's choice): background 0, pattern 1,
/// emblem 0, guild colours red, gold and white at mid brightness, no dye.
pub const DEFAULT_TABARD: GuildTabard = GuildTabard {
    background_colour: 0x47,
    pattern_colour: 0x67,
    emblem_colour: 0xF7,
    background: 0,
    pattern: 1,
    emblem: 0,
    dye: 0,
};

/// What an agent is drawn as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentKind {
    /// An NPC or monster: one model file carrying its own skeleton.
    Npc {
        /// The `.dat` file id (`NPC_UPDATE_PROPERTIES`).
        model_file_id: u32,
    },
    /// A composite monster: a skeleton file and the model files of its parts,
    /// every part skinned on the one skeleton (`NPC_UPDATE_MODEL`, 87's part
    /// list, is not decoded: the demo names them).
    CompositeNpc {
        /// The skeleton's `.dat` file id (its `0x0FA1`, no geometry).
        skeleton_file_id: u32,
        /// The parts' model file ids.
        parts: Vec<u32>,
    },
    /// A player character: a composite resolved from its appearance.
    Player {
        /// The appearance word.
        appearance: u32,
        /// Worn composite item ids, with their dyes.
        worn: Vec<WornPiece>,
    },
    /// An item on the ground (the item agent's model create,
    /// [`super::ground_item`]).
    GroundItem(GroundItem),
}

/// Which array a group's transform ids index. See the module docs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lookup {
    Compacted,
    Uncompacted,
}

/// A cube map a `DX9S` technique's layer names: level 0 of its six faces
/// (`R8G8B8A8`, +X -X +Y -Y +Z -Z), from a `DDS ` cube file — the only
/// container the client's cube load reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CubeTexture {
    /// The layer's `.dat` file id.
    pub file_id: u32,
    /// Face width.
    pub width: u32,
    /// Face height.
    pub height: u32,
    /// The six faces.
    pub faces: Vec<Vec<u8>>,
}

/// One agent model's parts, rig, animations and textures.
#[derive(Debug)]
pub struct AgentModel {
    parts: Vec<GeometryPart>,
    groups: Vec<GroupTable>,
    skeleton: Option<Arc<[u8]>>,
    /// `skeleton` parsed once, so no pose, point frame or link frame re-parses
    /// it; `None` when it does not parse.
    parsed: Option<SkeletonData>,
    lookup: Lookup,
    animations: AnimationSet,
    /// Wields `1..` resolved the same way (one slot per animation and wield);
    /// index `w − 1` for wield `w`.
    wielded: Vec<AnimationSet>,
    textures: Vec<SceneTexture>,
    /// The `DDS ` cube maps the parts' `DX9S` techniques name ([`CubeTexture`]).
    cubes: Vec<CubeTexture>,
    atlases: Vec<CharacterAtlas>,
    /// [`assemble::see_through`]'s answer, every part's [`PartDrawState::see_through`].
    see_through: bool,
    /// The union of the parts' model-space boxes.
    local: Option<Bounds>,
    /// The bounding cylinder's three slots, read before a rig mismatch
    /// could drop the skeleton.
    cylinders: [BoundingCylinder; 3],
    /// The skeleton's shader-constant tracks ([`AgentModel::part_constant`]).
    constant_tracks: ConstantTracks,
    /// The cloth pieces (the geometry's cloth build), each with the part
    /// that draws it.
    cloths: Vec<(usize, ClothRecord)>,
    /// The particle clouds (the geometry's cloud build), every file's.
    clouds: Vec<ModelCloud>,
    /// Per cloud file, its visibility-track object lists; with no cloud
    /// file, per lightning file.
    cloud_vis: Vec<VisObjectLists>,
    /// Per part, the visibility tracks whose object list names it (bit `i`:
    /// track `i`), from the last decoded file's submodel and cloth lists
    /// (`ModelRig::keep_vis`): what the per-frame visibility reads
    /// ([`AgentModel::part_vis_hidden`]). Empty when no track names a part.
    /// Exact for a model of one file, as every NPC's and gadget's is.
    vis_hiders: Box<[u32]>,
    /// A composite's emitter points (the geometry combine), after the
    /// skeleton's action points ([`ModelCloud::bind_own_points`]); empty
    /// for a model of one file.
    emitter_points: Vec<super::clouds::EmitterAnchor>,
    /// The lightning (the geometry's lightning build), every file's.
    lightnings: Vec<ModelLightning>,
    /// The skeleton file's `0x0FA6` name table as `.dat` file ids (`None`
    /// for an entry that is not one): what [`AgentModel::sounds`] names.
    sound_files: Vec<Option<u32>>,
    /// Each `0x0FA8` additional animation file's `0x0FA1`, in table order
    /// (`None`: it would not load); a sequence whose animation file is `k`
    /// evaluates on entry `k − 1` ([`AgentModel::skeleton_for`]).
    additional: Vec<Option<Arc<[u8]>>>,
    /// `additional` parsed once, slot for slot (`None`: not loaded, or it
    /// does not parse).
    additional_parsed: Vec<Option<SkeletonData>>,
    /// What the load cost ([`AgentModel::load_phases`]).
    phases: LoadPhases,
    /// The geometry class flags (`0` when none parsed).
    geometry_flags: u32,
    /// [`AgentModel::dye_mask`].
    dye_mask: Option<u32>,
}

/// One part as the draw path takes it: descriptor, vertex block, indices,
/// the model-space box, the composite atlas slot, the base texture's `.dat`
/// id, and the alpha test. `eden-cli` destructures it; see
/// [`crate::CharacterPart`] for why a tuple.
pub type AgentPartRef<'a> = (
    MeshDesc,
    &'a [u8],
    &'a [u8],
    [f32; 3],
    [f32; 3],
    Option<usize>,
    Option<u32>,
    PartAlphaTest,
);

/// One frame's pose: a palette per part, in part order, and the world box.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AgentPose {
    /// One palette per part: one world-space matrix per vertex group.
    pub palettes: Vec<Vec<PaletteRows>>,
    /// A conservative world box: see [`AgentModel::pose`].
    pub bounds: Bounds,
}

impl AgentModel {
    /// What this model's load cost ([`LoadPhases`]); zero for a phase its
    /// kind does not run.
    #[must_use]
    pub const fn load_phases(&self) -> &LoadPhases {
        &self.phases
    }

    /// Which additional animation files loaded: index `k − 1` for animation
    /// file `k`.
    #[must_use]
    pub fn additional_loaded(&self) -> Vec<bool> {
        self.additional.iter().map(Option::is_some).collect()
    }

    /// The skeleton `sequence` is evaluated on (the model's own, or its
    /// additional file's, for the current and the outgoing clip alike; its
    /// transforms, hierarchy and keys all come from that skeleton). The model's
    /// own for `None`, a local sequence, or an additional file that did not
    /// load.
    #[must_use]
    pub fn skeleton_for(&self, sequence: Option<u32>) -> Option<Skeleton<'_>> {
        let k = self.resolved_animation(sequence)?;
        self.animation_skeleton(k)
    }

    /// Which skeleton [`AgentModel::skeleton_for`] poses
    /// `sequence` on: `0` the model's own, `k` its additional file `k`
    /// (one that did not load or parse falls back to `0`, as there).
    #[must_use]
    pub fn resolved_animation(&self, sequence: Option<u32>) -> Option<usize> {
        let own = self.skeleton()?;
        let k = sequence
            .and_then(|s| own.sequence(s))
            .map_or(0, Sequence::animation_file);
        let Some(index) = usize::from(k).checked_sub(1) else {
            return Some(0);
        };
        Some(
            if self
                .additional_parsed
                .get(index)
                .and_then(Option::as_ref)
                .is_some()
            {
                usize::from(k)
            } else {
                0
            },
        )
    }

    /// The skeleton of animation source `k`
    /// ([`AgentModel::resolved_animation`]).
    #[must_use]
    pub fn animation_skeleton(&self, k: usize) -> Option<Skeleton<'_>> {
        match k.checked_sub(1) {
            None => self.skeleton(),
            Some(index) => self
                .additional_parsed
                .get(index)
                .and_then(Option::as_ref)
                .map(|data| data.skeleton()),
        }
    }

    /// The bytes animation source `k` was parsed from, and
    /// how many sources there are (`1 +` the additional files).
    #[must_use]
    pub fn animation_bytes(&self, k: usize) -> Option<&[u8]> {
        match k.checked_sub(1) {
            None => self.skeleton.as_deref(),
            Some(index) => self
                .additional_parsed
                .get(index)
                .and_then(Option::as_ref)
                .and(self.additional.get(index).and_then(Option::as_deref)),
        }
    }

    /// `1 +` the additional animation files.
    #[must_use]
    pub fn animation_sources(&self) -> usize {
        self.additional.len().saturating_add(1)
    }

    /// The geometry class flags, from the geometry header.
    #[must_use]
    pub const fn geometry_class_flags(&self) -> u32 {
        self.geometry_flags
    }

    /// The preferred link point from the skeleton's header, `None` for `0` or
    /// no skeleton.
    #[must_use]
    pub fn preferred_link_point(&self) -> Option<u32> {
        self.skeleton()
            .map(|s| s.preferred_link_point())
            .filter(|&p| p != 0)
    }

    /// Resolves the animation states through `tables`, the client's tables read from
    /// the game executable, for every wield the tables hold.
    pub fn resolve_animations(&mut self, tables: &AnimationTables) {
        if let Some(skeleton) = self.parsed.as_ref().map(SkeletonData::skeleton) {
            let additional = self.additional_loaded();
            let count = u8::try_from(tables.wield_count()).unwrap_or(u8::MAX);
            let mut sets =
                (DEFAULT_WIELD..count.max(DEFAULT_WIELD.saturating_add(1))).map(|wield| {
                    AnimationSet::resolve(&skeleton, wield, tables)
                        .with_additional(additional.clone())
                });
            self.animations = sets.next().unwrap_or_default();
            self.wielded = sets.collect();
        }
    }

    /// The pick cylinder, the bounding cylinder `(model, 1)`.
    #[must_use]
    pub fn pick_cylinder(&self) -> BoundingCylinder {
        self.cylinders[PICK_CYLINDER]
    }

    /// The bounding cylinder `(model, 0)`: the height a linked item's
    /// scale reads ([`super::link::link_scale`]).
    #[must_use]
    pub fn link_cylinder(&self) -> BoundingCylinder {
        self.cylinders[super::link::LINK_SCALE_CYLINDER]
    }

    /// The bounding cylinder `(model, slot)` as
    /// `CharacterGeometry::bounding_cylinder` gives it, `[radius, top,
    /// bottom]`: `None` without a skeleton or past slot 2.
    #[must_use]
    pub fn bounding_cylinder(&self, slot: usize) -> Option<[f32; 3]> {
        self.parsed.as_ref()?;
        let c = self.cylinders.get(slot)?;
        Some([c.radius, c.top, c.bottom])
    }

    /// The preferred link scale before its `0 -> 1`: the skeleton's, `0.0`
    /// without a skeleton.
    #[must_use]
    pub fn preferred_link_scale(&self) -> f32 {
        self.skeleton()
            .map_or(0.0, |skeleton| skeleton.preferred_link_scale())
    }

    /// The skeleton header's class flags, `0` with no skeleton.
    #[must_use]
    pub fn skeleton_class_flags(&self) -> u32 {
        self.skeleton().map_or(0, |skeleton| skeleton.class_flags())
    }

    /// Sequence `index`'s length in seconds (`ticks × 1e-5`), if the model
    /// has it.
    #[must_use]
    pub fn sequence_seconds(&self, index: u32) -> Option<f32> {
        let skeleton = self.skeleton()?;
        let ticks = skeleton.sequence(index)?.duration_ticks();
        #[allow(
            clippy::cast_precision_loss,
            reason = "a sequence is well under 2^24 ticks (168 s)"
        )]
        Some(ticks as f32 * eden_particles::clock::TICK_SECONDS)
    }

    /// How many parts decoded.
    #[must_use]
    pub fn len(&self) -> usize {
        self.parts.len()
    }

    /// Whether no part decoded (an emitter-only model).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// Whether the model has a skeleton to pose (else it draws rigid).
    #[must_use]
    pub fn is_rigged(&self) -> bool {
        self.skeleton.is_some()
    }

    /// The states this model resolved to sequences.
    #[must_use]
    pub const fn animations(&self) -> &AnimationSet {
        &self.animations
    }

    /// The states resolved for `wield` (the wield id); the default wield's
    /// for one the tables did not hold.
    #[must_use]
    pub fn animations_for(&self, wield: u8) -> &AnimationSet {
        usize::from(wield)
            .checked_sub(1)
            .and_then(|i| self.wielded.get(i))
            .unwrap_or(&self.animations)
    }

    /// The parsed skeleton, for [`AgentAnimator::update`].
    #[must_use]
    pub fn skeleton(&self) -> Option<Skeleton<'_>> {
        self.parsed.as_ref().map(SkeletonData::skeleton)
    }

    /// Test-only: each part's geoset, in part order.
    #[cfg(test)]
    pub(crate) fn part_geosets(&self) -> Vec<u32> {
        self.parts.iter().map(|part| part.geoset).collect()
    }

    /// The skeleton's shader-constant tracks.
    #[must_use]
    pub const fn constant_tracks(&self) -> &ConstantTracks {
        &self.constant_tracks
    }

    /// The model's cloth pieces, in file order, each with the part that
    /// draws it.
    #[must_use]
    pub fn cloths(&self) -> &[(usize, ClothRecord)] {
        &self.cloths
    }

    /// The model's particle clouds, every file's in load order.
    #[must_use]
    pub fn clouds(&self) -> &[ModelCloud] {
        &self.clouds
    }

    /// Per cloud file, its visibility-track object lists.
    #[must_use]
    pub fn cloud_vis(&self) -> &[VisObjectLists] {
        &self.cloud_vis
    }

    /// The skeleton's visibility tracks; `None` without a skeleton or when
    /// they will not parse.
    #[must_use]
    pub fn vis_tracks(&self) -> Option<VisTracks<'_>> {
        let skeleton = self.skeleton()?;
        VisTracks::parse(skeleton.vis_track_bytes(), skeleton.vis_track_count()).ok()
    }

    /// The model's visibility latch at `tick`: its own tracks stepped from
    /// the all-shown build state ([`eden_assets::animation::vis::evaluate`]'s
    /// rule), read in place. `None` when no track names a part (nothing ever
    /// hides). The parts it hides: [`Self::part_vis_hidden`].
    #[must_use]
    pub fn vis_latch(&self, tick: i32) -> Option<VisLatch> {
        if self.vis_hiders.is_empty() {
            return None;
        }
        let skeleton = self.skeleton()?;
        let tracks = VisTracks::each(skeleton.vis_track_bytes(), skeleton.vis_track_count());
        let mut latch = VisLatch::default();
        latch.step_each(tracks, tick, |_, _| {});
        Some(latch)
    }

    /// Whether `latch` ([`Self::vis_latch`]) hides part `part`: a track
    /// naming it reads hidden. The model's visibility-track animate hides
    /// submodel `i` (geoset `i`) and cloth `i` (the cloth piece's part).
    #[must_use]
    pub fn part_vis_hidden(&self, part: usize, latch: &VisLatch) -> bool {
        let mask = self.vis_hiders.get(part).copied().unwrap_or(0);
        (0..32_u32).any(|i| {
            mask.checked_shr(i).is_some_and(|m| m & 1 == 1)
                && usize::try_from(i).is_ok_and(|i| !latch.shows(i))
        })
    }

    /// The parts the model's own visibility tracks hide at `tick`, in part
    /// order ([`Self::vis_latch`], [`Self::part_vis_hidden`]). A gadget's
    /// flag stand (`0x212DB`) hides its flag (submodel 0, cloth 0) through
    /// its deactivated clip `0x36f05e31` and shows it through the activated
    /// `0x35e6ae29`.
    #[must_use]
    pub fn vis_hidden_parts(&self, tick: i32) -> Vec<usize> {
        let Some(latch) = self.vis_latch(tick) else {
            return Vec::new();
        };
        (0..self.parts.len())
            .filter(|&part| self.part_vis_hidden(part, &latch))
            .collect()
    }

    /// The time the visibility tracks read under `animator`: its tick, or
    /// at rest sequence 0's start (`vis::default_state`'s rule).
    #[must_use]
    pub fn vis_tick(&self, animator: &AgentAnimator) -> i32 {
        animator.tick().unwrap_or_else(|| self.rest_vis_tick())
    }

    /// The time the visibility tracks read at rest: sequence 0's start.
    #[must_use]
    pub fn rest_vis_tick(&self) -> i32 {
        self.skeleton()
            .and_then(|skeleton| skeleton.sequence(0).map(Sequence::start))
            .unwrap_or(0)
    }

    /// The model's lightning, every file's in load order.
    #[must_use]
    pub fn lightnings(&self) -> &[ModelLightning] {
        &self.lightnings
    }

    /// The cube maps the parts' `DX9S` techniques sample ([`CubeTexture`]).
    #[must_use]
    pub fn cubes(&self) -> &[CubeTexture] {
        &self.cubes
    }

    /// The `.dat` id of the texture whose alpha says where a held item's dye
    /// takes ([`super::ground_item::ItemDye::recolour_masked`]); not among
    /// [`Self::textures`], which are drawn. `None`: the dye takes everywhere.
    #[must_use]
    pub const fn dye_mask(&self) -> Option<u32> {
        self.dye_mask
    }

    /// Every texture the parts draw with (`load_part_textures`: base and
    /// stage-program textures), decoded once per `.dat` id.
    #[must_use]
    pub fn textures(&self) -> &[SceneTexture] {
        &self.textures
    }

    /// The composite atlases (players only).
    #[must_use]
    pub fn atlases(&self) -> &[CharacterAtlas] {
        &self.atlases
    }
}

#[cfg(test)]
mod seam_spread {
    use std::collections::HashMap;

    use eden_assets::model::{GroupIndex, PoseMatrix};

    /// **Retail, a measurement:** the bare `p100000` player's seam copies,
    /// welded at rest, posed over its first 3 s (60 ticks). Prints the
    /// largest distance two copies of one seam vertex reach and how many
    /// copies are skinned to another transform set than their key's first.
    /// Asserts both are zero, the seam-group pass's effect.
    #[test]
    #[ignore = "requires the real Gw.dat (4.2 GB)"]
    fn the_bare_players_seam_copies_under_its_animation() {
        let Some(path) = crate::retail_dat::game_dat() else {
            return;
        };
        let source = eden_store::LegacyArchiveSource::open(std::path::Path::new(&path))
            .expect("the archive opens");
        let kind = super::AgentKind::Player {
            appearance: 0x0010_0000,
            worn: Vec::new(),
        };
        let model = super::AgentModel::load(&source, &kind).expect("the player loads");
        let mut worst = (0.0_f32, 0_i32);
        for step in 0..60 {
            let tick = step * 50_000;
            let palettes = model.palettes_at_root(Some(tick), PoseMatrix::IDENTITY);
            let mut by_key: HashMap<(u32, u32), Vec<[f32; 3]>> = HashMap::new();
            for (part, palette) in model.parts.iter().zip(&palettes) {
                let Some(group_at) = part.desc.group_offset else {
                    continue;
                };
                let stride = usize::from(part.desc.stride.get());
                for &[v, a, b] in &part.seams {
                    let Some(base) = usize::try_from(v).ok().map(|v| v * stride) else {
                        continue;
                    };
                    let Some(vertex) = part.vertices.get(base..base + stride) else {
                        continue;
                    };
                    let word = |at: usize| {
                        vertex
                            .get(at..at + 4)
                            .and_then(|w| <[u8; 4]>::try_from(w).ok())
                            .unwrap_or_default()
                    };
                    let group = u32::from_le_bytes(word(usize::from(group_at.get())));
                    let Some(m) = usize::try_from(group).ok().and_then(|g| palette.get(g)) else {
                        continue;
                    };
                    let p = [0, 4, 8].map(|at| f32::from_le_bytes(word(at)));
                    let placed = m.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3]);
                    by_key.entry((a, b)).or_default().push(placed);
                }
            }
            for points in by_key.values() {
                for q in points {
                    let d = q
                        .iter()
                        .zip(points[0])
                        .map(|(x, y)| (x - y) * (x - y))
                        .sum::<f32>()
                        .sqrt();
                    if d > worst.0 {
                        worst = (d, tick);
                    }
                }
            }
        }
        let mut first: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
        let (mut copies, mut other_bones) = (0_usize, 0_usize);
        for (part, groups) in model.parts.iter().zip(&model.groups) {
            let Some(group_at) = part.desc.group_offset else {
                continue;
            };
            let stride = usize::from(part.desc.stride.get());
            for &[v, a, b] in &part.seams {
                let at = usize::try_from(v)
                    .unwrap_or(usize::MAX)
                    .saturating_mul(stride)
                    + usize::from(group_at.get());
                let Some(group) = part
                    .vertices
                    .get(at..at + 4)
                    .and_then(|w| <[u8; 4]>::try_from(w).ok())
                    .map(u32::from_le_bytes)
                else {
                    continue;
                };
                let mut ids: Vec<u32> = groups
                    .transforms_of(GroupIndex(group))
                    .map_or_default(|t| t.iter().map(|id| id.0).collect());
                ids.sort_unstable();
                copies += 1;
                if *first.entry((a, b)).or_insert_with(|| ids.clone()) != ids {
                    other_bones += 1;
                }
            }
        }
        println!(
            "seam copies {copies}, skinned to another transform set than their key's first: {other_bones}; \
             the largest posed spread {} at tick {}",
            worst.0, worst.1
        );
        assert!(copies > 0, "the player's parts carry seams");
        // The seam-group pass skins every copy to its key's union group, so no
        // copy is left on another transform set and the copies never part.
        assert_eq!(other_bones, 0, "every copy shares its key's group");
        assert!(worst.0 < 1e-4, "the seam copies stay together posed");
    }
}
