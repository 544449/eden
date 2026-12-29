//! Agents as drawable, animated models: agent -> model file(s) -> posed parts.
//!
//! ```text
//! crate::world::WorldSnapshot rows (point, z, direction, movement_animation, model_id)
//!     | frames_from tagged model id -> AgentKind (AgentKinds), rows -> AgentFrame
//!     | DrawnFacings::ease the view's eased facing and the state it picks (facing.rs)
//!     | AgentScene::sync loads each distinct AgentKind once (model.rs)
//!     | AgentScene::advance state -> sequence -> clock (sequences.rs)
//!     v
//! AgentScene::pose(id) -> AgentPose { a world-space palette per part, a box }
//! ```
//!
//! The movement state is the world model's (`crate::world::movement_animation`,
//! the snapshot's `movement_animation`); this module maps a row onto a model
//! and plays it. Renderer-neutral: palettes cross as `[[f32; 4]; 3]` rows and
//! parts as the same tuple shape the character and prop paths use, so
//! `eden-cli` joins this to `eden-render` without naming either side's types
//! (the crate boundaries).
//!
//! # What this does not model
//!
//! - **Composite monsters** (`NPC_UPDATE_MODEL` 87's part list): an NPC is its
//!   one model file here.
//! - **Additional animation files** (`0x0FA8`): a state whose keys live in
//!   one plays idle instead ([`sequences`]).
//! - **The player's height scale**. The weapons
//!   are linked models ([`link`], [`AgentScene::link_frame`]), undyed.

mod actions;
mod advance;
pub mod attack;
pub mod blend;
pub mod cast;
pub mod class_override;
pub mod cloth;
pub mod clouds;
mod control;
pub mod crossfade;
pub mod death;
pub mod stun;
// The model deformers (lip sync, statements 55-58).
pub mod deformer;
pub mod dress;
pub mod effects;
pub mod emitter_vertices;
// The Collector's Edition dance effects.
pub mod emote_effects;
pub mod facing;
mod frames;
pub mod gadget;
pub mod ghost;
pub mod ground_item;
mod kinds;
pub mod lightning;
pub mod link;
pub mod load_cache;
pub mod load_phases;
mod loader;
pub mod model;
pub mod part_bound;
mod posing;
pub mod pregame_idle;
pub mod projectile;
mod queries;
pub mod sequences;
mod simulate;
pub mod streak;
mod sync;
pub mod synthetic;
pub mod warmup;
pub mod weapon_skin;
pub mod wield;
pub mod workers;
pub mod world_flags;

#[cfg(test)]
mod forms_census;
#[cfg(test)]
mod pose_cost;
pub mod sample_share;
#[cfg(test)]
mod survey;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

pub use eden_assets::animation::vis::VisLatch;
/// Which archive the session's chains put behind Eden's container.
pub use eden_store::archive_unless_container;
pub use kinds::{AgentKinds, GADGET_SCALE_UNIT, adjustment_scale_percent, frames_from};
pub use load_cache::{CacheStats, LoadCacheStats, SharedDecodes};
pub use load_phases::LoadPhases;
pub use loader::{AgentLoader, AgentModelError};
pub use model::{AgentKind, AgentModel, AgentPartRef, AgentPose, CubeTexture};
use posing::{PlacedSlot, agent_pose, drawn_pose, held_bone_matrices, placed_points, placed_pose};
pub use sequences::{
    AgentAnimator, AnimationSet, AnimationTables, AnimationTablesError, IDLE, SequenceFallbacks,
    SequenceFallbacksError,
};
pub(crate) use simulate::cloths_due;
use simulate::{
    advance_cloths, advance_cloths_at, advance_cloths_posed, advance_emitters_at,
    advance_lightnings, carry_clouds, cloth_bones, keeps_cloud_spaces,
};
pub use warmup::AgentWarmup;

use eden_assets::composite::emblem::GuildTabard;

use crate::props::animation::PaletteRows;
use crate::world::{CharAnimation, WorldSnapshot};

/// Where an agent stands and which way it faces: the per-frame placement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// Game world position, `-Z` up; `z` is the ground under the agent.
    pub position: [f32; 3],
    /// The facing: need not be unit, see [`Placement::facing_unit`].
    pub facing: [f32; 2],
    /// Uniform scale (`1.0` until the height and class scales are read).
    pub scale: f32,
}

/// One snapshot row, mapped onto a model: what [`AgentScene::sync`] takes.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentFrame {
    /// The agent id (`AGENT_SPAWNED`).
    pub agent_id: u32,
    /// What it is drawn as.
    pub kind: AgentKind,
    /// Where it stands.
    pub placement: Placement,
    /// The movement state (the row's `movement_animation`), `None` standing.
    pub state: Option<CharAnimation>,
    /// The wield id ([`wield`]): the slot row its states resolve through.
    pub wield: u8,
    /// A player's cape: the tabard its composite shows ([`dress::shown_cape`]).
    pub cape: Option<GuildTabard>,
}

impl AgentFrame {
    /// The model this frame draws ([`ModelKey`]).
    #[must_use]
    pub fn key(&self) -> ModelKey {
        ModelKey {
            kind: self.kind.clone(),
            cape: self.cape,
        }
    }
}

/// What one model is loaded from: the kind, and for a player the tabard its
/// cape shows (the player composite's emblem show puts the cape on the composite),
/// so two players in one armour but different guilds draw
/// two models.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelKey {
    /// What the agent is.
    pub kind: AgentKind,
    /// Its cape's tabard; `None` draws none.
    pub cape: Option<GuildTabard>,
}

impl From<AgentKind> for ModelKey {
    /// `kind` with no cape.
    fn from(kind: AgentKind) -> Self {
        Self { kind, cape: None }
    }
}

/// A linked item's link to its agent ([`AgentScene::set_link`]).
#[derive(Debug, Clone)]
struct LinkHold {
    /// The agent it hangs on.
    parent: u32,
    /// The link ([`link::LINK_POINTS`]).
    link: usize,
    /// Its own sequence clock.
    clock: link::LinkClock,
    /// This frame's world frame ([`AgentScene::child_link_frame`]); `None`
    /// while the parent's point is missing (nothing drawn).
    frame: Option<ghost::LinkFrame>,
}

/// One agent's live state.
#[derive(Debug, Clone)]
struct Held {
    model: usize,
    animator: AgentAnimator,
    placement: Placement,
    state: Option<CharAnimation>,
    /// The wield id: which of the model's sets its states resolve in.
    wield: u8,
    /// One simulation per cloth piece of the model ([`cloth`]).
    cloths: Vec<cloth::ClothSim>,
    /// The model's particle clouds on this agent ([`clouds`]).
    clouds: clouds::CloudSims,
    /// The model's lightning on this agent ([`lightning`]) and its stream.
    lightnings: (Vec<lightning::LightningSim>, eden_particles::MsvcRand),
    /// A linked item: posed under its agent's link, by its own clock.
    link: Option<LinkHold>,
    /// A gadget: posed by its state's sequence ([`gadget`]).
    gadget: Option<gadget::GadgetClock>,
    /// A placed ghost (a projectile, an effect at a point): the frame and
    /// tick it is posed at ([`AgentScene::set_placed`]); its emitters ride
    /// them, not [`Held::placement`].
    placed: Option<(ghost::LinkFrame, Option<i32>)>,
    /// The root its clouds last stepped under: the next step carries them
    /// by the motion since ([`clouds::motion`]), as the client keeps a
    /// cloud in its model's space.
    cloud_root: Option<[[f32; 4]; 3]>,
    /// A placed ghost that follows an agent: its particles ride it
    /// ([`AgentScene::set_placed`]); a projectile's do not.
    placed_carries: bool,
    /// The agent a linked effect hangs on, whose model its shape-2
    /// emitters spawn on ([`AgentScene::set_vertex_parent`]).
    vertex_parent: Option<u32>,
    /// The emote's links and dancer ([`emote_effects`]).
    emote_effects: emote_effects::EmoteEffects,
    /// The frame's world-space pose, shared by its readers ([`placed_pose`]).
    placed_pose: PlacedSlot,
    /// Out of the client's agent working set this frame
    /// ([`AgentScene::set_culled`]): its cloth and particles do not step.
    culled: bool,
    /// Its model's ambient sounds were handed out ([`ModelSound`]).
    ambient_started: bool,
    /// This model instance's number ([`AgentScene::sound_root`]): a new one
    /// for every spawn, a model swap's among them.
    instance: u32,
}

/// What [`AgentScene::sync`] changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncReport {
    /// Agents that appeared, with the model index each draws.
    pub spawned: Vec<(u32, usize)>,
    /// Agents that left.
    pub despawned: Vec<u32>,
    /// Agents whose model would not load (not drawn).
    pub refused: Vec<u32>,
}

/// Every drawn agent of one map, and the models they share.
#[derive(Debug, Default)]
pub struct AgentScene {
    models: Vec<(ModelKey, Option<AgentModel>)>,
    /// Each model's animation sources' shared ids.
    sample_ids: sample_share::SampleIds,
    /// Id-indexed (`eden_core::ids`).
    agents: eden_core::ids::IdMap<Held>,
    /// The camera the billboards face ([`AgentScene::set_view`]).
    view: Option<eden_assets::model::billboard::ViewBases>,
    /// The map's wind force ([`AgentScene::set_wind`]).
    wind: [f32; 3],
    /// The footsteps the last [`AgentScene::advance`] fired.
    steps: Vec<Footstep>,
    /// The model sounds the last [`AgentScene::advance`] started.
    sounds: Vec<ModelSound>,
    /// [`AgentScene::advance_split`].
    advance_split: [std::time::Duration; 2],
    /// Each agent's last status word (`240`/`241`), kept for an agent not drawn
    /// yet: its spawn applies it. Bounded by [`MAX_STATUSES`].
    statuses: BTreeMap<u32, u32>,
    /// The agents whose `174` override has not redrawn them
    /// yet ([`Self::class_override`]), bounded by [`MAX_STATUSES`].
    class_overridden: std::collections::BTreeSet<u32>,
    /// The emote effects raised and not yet taken
    /// ([`Self::take_emote_plans`]).
    emote_plans: Vec<emote_effects::EmotePlan>,
    /// The last model instance number handed out ([`Held::instance`]).
    instances: u32,
}

/// The most status words [`AgentScene`] keeps. **Eden's bound** over the
/// live agents (the words of removed agents go,
/// [`AgentScene::retain_statuses`]): past it a new agent's word is not kept
/// (it is applied when it is drawn).
pub const MAX_STATUSES: usize = 4096;

/// One sound play from the model's sound windows:
/// a placed sound of an agent's playing sequence whose time
/// the frame crossed — the cast animations' chants among them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelSound {
    /// The agent.
    pub agent_id: u32,
    /// The `.dat` file.
    pub file: u32,
    /// The record's position under the agent's placement (game world).
    pub position: [f32; 3],
    /// The record's model-space position: the client keeps it with the
    /// sound and places it under the instance again every frame
    /// ([`AgentScene::sound_root`]).
    pub local: [f32; 3],
    /// The model instance that started it ([`AgentScene::sound_root`]): a
    /// respawn or a model swap on the same agent is another instance.
    pub instance: u32,
    /// The sound record's play parameter.
    pub param: f32,
    /// The play's flags: [`MODEL_SOUND_FLAGS`] for a sequence's sound,
    /// [`AMBIENT_SOUND_FLAGS`] for an ambient one.
    pub flags: u32,
}

/// The sound windows' play flags: `0x801`; the client's `0x2801` variant is
/// never set here.
pub const MODEL_SOUND_FLAGS: u32 = 0x801;

/// The flags of a model's ambient sound play (`AgentModel::ambient_sounds`,
/// played in 3-D when the model instance is created): looping (`0x10`),
/// position updatable (`0x800`).
pub const AMBIENT_SOUND_FLAGS: u32 = 0x811;

/// One footstep trigger: what
/// adding a footprint takes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Footstep {
    /// The agent.
    pub agent_id: u32,
    /// Its model index ([`AgentScene::model`]).
    pub model: usize,
    /// The trigger's payload: `1` from event tag 6, `0` from tag 2.
    pub payload: u8,
    /// The agent's position (the map point's `x, y`).
    pub walker: [f32; 3],
    /// The foot: action point [`FOOT_POINT_1`] (payload 1) or
    /// [`FOOT_POINT_0`] (payload 0) under this frame's pose; the agent's
    /// position when the model has none.
    pub foot: [f32; 3],
    /// The agent's facing.
    pub facing: [f32; 2],
    /// The model's scale.
    pub scale: f32,
}

/// The action point the footstep trigger places a payload-1 print at.
pub const FOOT_POINT_1: u32 = 0x5f19_f6f2;
/// The action point for payload 0.
pub const FOOT_POINT_0: u32 = 0x0932_a411;

/// A cloud's bounding box as two corners ([`clouds::CloudSims::bounds`]).
pub type CloudBox = ([f32; 3], [f32; 3]);

/// Model slot `at` and its skeleton, when it loaded with one.
fn rig(
    models: &[(ModelKey, Option<AgentModel>)],
    at: usize,
) -> Option<(&AgentModel, eden_assets::model::Skeleton<'_>)> {
    let model = models.get(at)?.1.as_ref()?;
    Some((model, model.skeleton()?))
}
