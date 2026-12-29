//! Map props that **move** or **face the camera**: their per-frame pose.
//!
//! A prop whose model neither moves in sequence 0, carries a billboard
//! transform, nor starts sequence 0 away from the identity stays baked
//! (`crate::map_content::geometry`). Every other model is kept **unbaked, once**, as
//! model-space template parts, and each placed instance is drawn with a
//! world-space group palette recomputed here:
//!
//! 1. Skip an instance that was posed before and is now culled; the client
//!    pauses it too.
//! 2. Advance its clock by the frame's `dt` times the 7-entry jitter
//!    (`eden_particles::clock`, `crate::agent_model::crossfade`): a server
//!    sequence change fades the old clip out over 0.2 s, and with no fade
//!    running a looping clip over 0.2 s long blends across its seam, as an
//!    agent's. Assumed: the seam on an un-messaged prop rests on
//!    [`PROP_DEFAULT_FLAGS`] (`0`, which carries neither `2` nor `4`).
//! 3. `Pose::at_sequence_viewed` under the instance placement, sequence 0 by
//!    rule (`PROP_DEFAULT_SEQUENCE`), billboards turned to the view;
//!    while the outgoing clip weighs `w ≠ 0`, the blend of the two
//!    (`crate::agent_model::blend`).
//! 4. `group_palette` per part; the part's world box from its per-group boxes.
//!
//! The billboard view bases are `eden_assets::model::billboard`'s; a vertical camera keeps
//! the previous bases, as the client does.
//!
//! **The server's sequences** ([`PropAnimation::set_animation`]): `270
//! PropAnimation {tag, anim, b}` sets, on the prop with that map section-4 tag,
//! sequence id `PROP_ANIMATIONS[anim]` with flags [`prop_animation_flags`]. A
//! tagged prop's model is kept posed even when sequence 0 holds still, so the
//! set sequence can play.
//!
//! Nothing here names `eden-render`: the palette crosses as `[[f32; 4]; 3]`
//! (the crate boundaries), and the composition root hands it to
//! `Scene::set_posed`.
//!
//! Source: the shape follows two GWToolbox++ fixes (per-group palette on
//! props; the per-vertex group index must reach the vertex buffer -- theirs was
//! never written; billboards re-posed every frame). No code was
//! transcribed.

use std::sync::Arc;

use eden_assets::animation::vis::{VisLatch, VisObjectKind, VisObjectLists, VisTracks};
use eden_assets::map::PropInstance;
use eden_assets::model::billboard::ViewBases;
use eden_assets::model::{
    GroupTable, MeshDesc, PROP_DEFAULT_FLAGS, PROP_DEFAULT_SEQUENCE, Pose, PoseMatrix,
    SequencePlayback, Skeleton, SkeletonData, group_palette,
};
use eden_particles::clock::{prop_jitter, seconds_to_ticks};

use crate::agent_model::blend::{Clips, blended_pose_placed, blended_pose_viewed};
use crate::agent_model::crossfade::{Clip, CrossFade};
use crate::geometry::GeometryPart;

/// One palette slot: three rows of a 3x4, translation in `.w`
/// (`eden_render::mesh::PaletteMatrix`).
pub type PaletteRows = [[f32; 4]; 3];

/// A world-space box, `(min, max)`.
pub type Bounds = ([f32; 3], [f32; 3]);

/// Samples across sequence 0 that decide whether a model moves.
const MOTION_SAMPLES: i32 = 64;

/// A matrix element that moved by more than this counts as motion (the
/// census's `MOVE_EPS`, `real_prop_animation.rs`).
const MOTION_EPS: f32 = 1e-4;

/// One file's visibility object lists. They number the file's own geosets and
/// cloths, and a composite has many files.
#[derive(Debug, Default)]
pub(crate) struct FileVis {
    /// The file's first part and first cloth, in the model's.
    pub(crate) first: (usize, usize),
    /// Empty for a file with none, or whose lists will not walk.
    pub(crate) lists: VisObjectLists,
}

/// What `load_model_parts_with` keeps for a map prop: the `0x0FA1` bytes and
/// one `GroupTable` per appended part, in part order; with `cloth` set, each
/// cloth piece too, appended as a part (`geometry::cloth_part`) and
/// kept with its part index, and each file's particle clouds and lightning;
/// with `effects` set, the clouds and lightning alone, plus whether the model
/// has cloth pieces at all (`ModelRig::has_cloth`).
#[derive(Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts of one model's files"
)]
pub struct ModelRig {
    pub(crate) skeleton: Option<Vec<u8>>,
    /// The `0x0FA6` name table beside the skeleton (the model's sounds).
    pub(crate) sound_names: Option<Vec<u8>>,
    /// The `0x0FA8` additional animation files beside the skeleton.
    pub(crate) additional_files: Option<Vec<u8>>,
    pub(crate) groups: Vec<GroupTable>,
    pub(crate) cloth: bool,
    pub(crate) effects: bool,
    /// With `effects` (not `cloth`) set: the model carries cloth records,
    /// which `crate::props::effects` loads and simulates. A cloth-only prop
    /// (the Lion's Arch lighthouse 0x12389's banner) was never placed there.
    pub(crate) has_cloth: bool,
    pub(crate) cloths: Vec<(usize, eden_assets::model::cloth_record::ClothRecord)>,
    pub(crate) clouds: Vec<crate::agent_model::clouds::CloudSource>,
    pub(crate) lightnings: Vec<crate::agent_model::lightning::LightningFile>,
    /// A composite's skeleton-file texture channels, for a part file that
    /// carries no `0x0FA1` of its own (the lava torso's `0x45CC2`).
    pub(crate) skeleton_uv: Option<crate::part_stages::UvAnims>,
    /// A composite's skeleton `0x0FA1`, whose
    /// visibility tracks pair with a part file's own object lists when the
    /// file carries no skeleton (the Devourer Catapult's stinger bombs).
    pub(crate) composite_skeleton: Option<std::sync::Arc<[u8]>>,
    /// The first decoded file's geometry class flags.
    pub(crate) geometry_flags: Option<u32>,
    /// The first dye mask a decoded file names (`geometry::material::dye_mask`).
    pub(crate) dye_mask: Option<u32>,
    /// Each file's visibility object lists, in load order
    /// ([`ModelRig::keep_vis`]).
    pub(crate) vis: Vec<FileVis>,
    /// Decode the geosets the default state hides too (a set
    /// sequence's tracks can show them: phoenix 28108's subs 1-6), and list
    /// them in [`ModelRig::default_hidden`].
    pub(crate) keep_hidden: bool,
    /// The geosets `vis::default_state` hides, decoded under
    /// [`ModelRig::keep_hidden`].
    pub(crate) default_hidden: std::collections::BTreeSet<u32>,
    /// Upload a geoset that carries reduced LODs with its whole index block
    /// and their ranges (`GeometryPart::lods`), for the distance rule.
    pub(crate) keep_lods: bool,
}

/// Decodes one map prop model as `load_model_parts` does, keeping its rig.
///
/// A map's placed models are not all rigid single-group props; the ones that
/// move are posed here.
pub(crate) fn decode_model(
    source: &dyn eden_store::AssetSource,
    model_id: u32,
    parts: &mut Vec<GeometryPart>,
    keep_lods: bool,
) -> Result<ModelRig, &'static str> {
    let mut rig = ModelRig {
        effects: true,
        keep_hidden: true,
        keep_lods,
        ..ModelRig::default()
    };
    crate::geometry::load_model_parts_with(source, model_id, None, parts, Some(&mut rig))?;
    Ok(rig)
}

impl ModelRig {
    /// Keeps the model's `0x0FA1` chunk and its `0x0FA6` name table, when
    /// there is a rig to keep them in.
    pub(crate) fn keep_skeleton(
        rig: Option<&mut Self>,
        skeleton: Option<&[u8]>,
        sound_names: Option<&[u8]>,
        additional: Option<&[u8]>,
    ) {
        if let Some(rig) = rig {
            rig.skeleton = skeleton.map(<[u8]>::to_vec);
            rig.sound_names = sound_names.map(<[u8]>::to_vec);
            rig.additional_files = additional.map(<[u8]>::to_vec);
        }
    }

    /// Keeps the geometry's visibility object lists, which a server-set
    /// sequence's visibility tracks read each frame
    /// ([`PropAnimation::part_hidden`]). The file's first part is `part`; with
    /// no lists its parts are never hidden per frame.
    pub(crate) fn keep_vis(
        rig: Option<&mut Self>,
        part: usize,
        geometry: &[u8],
        texture_names: u32,
    ) {
        if let Some(rig) = rig {
            let lists = VisObjectLists::from_geometry(geometry, texture_names).unwrap_or_default();
            rig.vis.push(FileVis {
                first: (part, rig.cloths.len()),
                lists,
            });
        }
    }

    /// Keeps one appended part's group table, in part order.
    pub(crate) fn keep_groups(rig: Option<&mut Self>, groups: &GroupTable) {
        if let Some(rig) = rig {
            rig.groups.push(groups.clone());
        }
    }
}

/// Prop animation → sequence id, by the message's animation index (26
/// entries; an index past them is no animation). Rows 14 and 15 are equal.
pub const PROP_ANIMATIONS: [u32; 26] = [
    0x0000_0000,
    0x35e6_ae29,
    0x3d1f_8a72,
    0x31d3_edc8,
    0x3050_2bc2,
    0x30b2_61b9,
    0x3114_97b0,
    0x3176_cda7,
    0x31d9_039e,
    0x36f0_5e31,
    0xf763_34bd,
    0xcc89_3a74,
    0x3014_1df7,
    0x6ebf_21c4,
    0x3036_b0ec,
    0x3036_b0ec,
    0x3034_19c9,
    0x4ab1_f342,
    0xb303_d4b2,
    0x8b83_b5de,
    0x33dc_ad77,
    0x3caf_86a8,
    0x4582_5fd9,
    0x316d_40a5,
    0x3a40_19d6,
    0x4312_f307,
];

/// `270`'s `b` bit 0: the clip starts at its end, without a cross-fade.
pub const PROP_ANIM_AT_END: u32 = 0x1;
/// `270`'s `b` bit 1: the clip plays once.
pub const PROP_ANIM_ONCE: u32 = 0x2;

/// The sequence flags of `270`'s `b`: bit 0 → start at the end + no
/// cross-fade, bit 1 → one-shot (`eden_assets::model::SEQUENCE_FLAG_*`).
#[must_use]
pub const fn prop_animation_flags(b: u32) -> u32 {
    use eden_assets::model::{
        SEQUENCE_FLAG_NO_CROSSFADE, SEQUENCE_FLAG_ONE_SHOT, SEQUENCE_FLAG_START_AT_END,
    };
    let at_end = if b & PROP_ANIM_AT_END == 0 {
        0
    } else {
        SEQUENCE_FLAG_START_AT_END | SEQUENCE_FLAG_NO_CROSSFADE
    };
    let once = if b & PROP_ANIM_ONCE == 0 {
        0
    } else {
        SEQUENCE_FLAG_ONE_SHOT
    };
    at_end | once
}

/// The animation an offline map plays on its server-tagged props
/// ([`PropAnimation::play_idle`]): **OURS**, not a client rule. A prop's
/// sequence is set only by the server's `270`, and unset it is the table's
/// first sequence. Assumed: animation 1 (sequence id `0x35e6ae29`) is the
/// gadgets' resting state.
pub const GADGET_IDLE_ANIMATION: usize = 1;

/// One frame's input to [`PropAnimation::update`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameStep {
    /// Seconds since the previous frame. `0.0` poses without advancing.
    pub dt: f32,
    /// `target - eye` in game world space, or `None` to keep the last view.
    pub view_direction: Option<[f32; 3]>,
}

/// Fewer scheduled poses than this stay on the calling
/// thread ([`PropAnimation::pose_on`]).
const POSE_POOL_MIN: usize = 64;

/// What one [`PropAnimation::update`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UpdateStats {
    /// Instances posed this frame.
    pub posed: usize,
    /// Instances skipped because they are culled (clock paused).
    pub culled: usize,
    /// Parts whose palette was handed out.
    pub parts: usize,
}

/// Every animated model and placed instance of one map.
#[derive(Debug, Clone, Default)]
pub struct PropAnimation {
    models: Vec<AnimatedModel>,
    /// Model file id -> `models` index.
    by_id: std::collections::BTreeMap<u32, usize>,
    instances: Vec<AnimatedInstance>,
    /// Map prop index -> its first `instances` index
    /// ([`PropAnimation::instance_of_prop`], asked per effect instance per
    /// frame).
    by_prop: std::collections::HashMap<usize, usize>,
    view: Option<ViewBases>,
    frame: u64,
    /// The map's section-4 tags: tag -> `instances` index (the first
    /// record of a tag; assumed: the client holds one).
    tags: std::collections::BTreeMap<u16, usize>,
    /// The last [`PropAnimation::update`]'s (or
    /// [`PropAnimation::prime`]'s) sound windows ([`PropAnimation::sound_windows`]).
    sound_windows: Vec<(usize, u32, i32, i32)>,
    /// Every clock steps by the frame's own `dt`, unjittered
    /// ([`PropAnimation::scene`]).
    steady: bool,
    /// The pregame's bird rig and the instances it places
    /// (`birds.rs`); `None` everywhere else.
    birds: Option<crate::scene::birds::BirdFlock>,
    /// The instances the last [`PropAnimation::pose_on`]
    /// posed, in pose order ([`PropAnimation::emit_posed`]).
    posed: Vec<usize>,
}

#[derive(Debug, Clone)]
struct AnimatedModel {
    model_id: u32,
    /// The rig's skeleton, parsed once at load and lent to each pose.
    skeleton: SkeletonData,
    parts: Vec<ModelPart>,
    /// Index of the first template part in `MapProps`' part list.
    first_template: usize,
    playback: Option<SequencePlayback>,
    moves: bool,
    billboard: bool,
    instances: Vec<usize>,
    /// The geometry's visibility object lists, when it has any.
    vis: Option<VisObjectLists>,
    /// The geosets the load-time default state hides
    /// ([`ModelRig::default_hidden`]): hidden while the instance's clock
    /// does not run.
    default_hidden: std::collections::BTreeSet<u32>,
}

#[derive(Debug, Clone)]
struct ModelPart {
    /// The geoset the part is (`GeometryPart::geoset`): a visibility
    /// object's submodel index; a cloth piece's
    /// sentinel matches none.
    geoset: u32,
    groups: GroupTable,
    /// Model-space box of each group's vertices; `None` for a group no
    /// vertex selects.
    boxes: Vec<Option<Bounds>>,
}

#[derive(Debug, Clone)]
struct AnimatedInstance {
    model: usize,
    /// The instance's index in the map's prop array: the jitter phase.
    prop_index: usize,
    root: PoseMatrix,
    /// The playing clip, under [`PROP_DEFAULT_FLAGS`] or the server's.
    clip: Option<Clip>,
    /// The instance's cross-fade (as an agent's:
    /// `crate::agent_model::crossfade`).
    fade: CrossFade,
    /// The outgoing clip's last weight; `0` draws the clip alone.
    blend: f32,
    /// The server set its sequence ([`PropAnimation::set_animation`]): its
    /// clock runs whether or not its model moves in sequence 0.
    set: bool,
    palettes: Vec<Vec<PaletteRows>>,
    bounds: Vec<Bounds>,
    union: Bounds,
    posed: bool,
    /// The visibility tracks' latch, stepped every frame its clock runs
    /// ([`PropAnimation::part_hidden`]).
    vis: VisLatch,
    /// The submodels its falling edges hid and no rising edge showed again.
    vis_hidden: std::collections::BTreeSet<u32>,
    /// The explorer's override ([`PropAnimation::set_override`]).
    overridden: SequenceOverride,
    /// The server's last `270` for it, `(sequence, flags)`.
    server: Option<(u32, u32)>,
    /// It plays the offline idle ([`PropAnimation::play_idle`]).
    idle: bool,
}

/// (OURS, the explorer): what one posed prop instance plays,
/// over the global rule (the server's `270`, else the offline idle while
/// its switch is on, else the model's first sequence).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SequenceOverride {
    /// The global rule.
    #[default]
    Default,
    /// [`GADGET_IDLE_ANIMATION`], when the model has it.
    Idle,
    /// The model's first sequence: the client's unset prop sequence.
    Sequence0,
    /// The model's sequence with this id, else its first.
    Sequence(u32),
    /// The playing clip held at this tick (clamped into its window).
    Frozen(i32),
}

/// For the explorer's sequence timeline: one posed prop instance's playing
/// clip, in ticks on the model's timeline ([`PropAnimation::timeline`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SequenceTimeline {
    /// The sequence's first tick.
    pub start: i32,
    /// Its last tick.
    pub end: i32,
    /// Where a looping clip wraps back to (`[start, loop_point)` plays once).
    pub loop_point: i32,
    /// The clip's current tick, in `[start, end]`.
    pub time: i32,
    /// It plays once and holds its last frame (`SEQUENCE_FLAG_ONE_SHOT`).
    pub once: bool,
    /// Its clock is held (`SEQUENCE_FLAG_FROZEN`).
    pub paused: bool,
}

/// Where a posed instance's playing sequence came from
/// ([`PropAnimation::playing`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SequenceSource {
    /// The explorer's override.
    Override(SequenceOverride),
    /// The server's `270`.
    Server,
    /// The offline viewer's idle (OURS).
    OfflineIdle,
    /// The model's first sequence (the client's unset prop sequence).
    FirstRow,
}

/// What a posed prop instance plays now
/// ([`PropAnimation::instance_state`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceState {
    /// Its model's `.dat` file id.
    pub model_id: u32,
    /// Its index in the map's prop array.
    pub prop_index: usize,
    /// Its server tag (map section 4), if it has one.
    pub tag: Option<u16>,
    /// The playing sequence's index in the model's table.
    pub sequence_index: Option<u32>,
    /// The playing sequence's id.
    pub sequence_id: Option<u32>,
    /// The clip's tick.
    pub tick: Option<i32>,
    /// The clip's sequence-set flags.
    pub flags: u32,
    /// The model's sequences: `(id, start, end)`, in table order.
    pub sequences: Vec<(u32, i32, i32)>,
    /// Its parts' geosets, in part order.
    pub geosets: Vec<u32>,
    /// The geosets its visibility tracks hide now (meaningful while
    /// `vis_runs`).
    pub hidden_geosets: std::collections::BTreeSet<u32>,
    /// Its visibility tracks are stepped (it has lists and its clock runs).
    pub vis_runs: bool,
    /// The explorer's override.
    pub overridden: SequenceOverride,
    /// The server's last `270`: `(sequence, flags)`.
    pub server: Option<(u32, u32)>,
    /// It plays the offline idle.
    pub idle: bool,
}

impl AnimatedInstance {
    /// Steps the instance by `ticks`: the clip advances, then the outgoing
    /// clip's weight — a fade's while one runs, else the loop seam's
    /// (`crate::agent_model::crossfade`).
    ///
    /// The new sound windows for the clip it moved go to `sounds` as `(prop
    /// index, sequence, from, to)` ([`clip_sound_windows`]).
    fn animate_time(
        &mut self,
        skeleton: &Skeleton<'_>,
        ticks: i32,
        sounds: &mut Vec<(usize, u32, i32, i32)>,
    ) {
        let before = self.clip;
        self.blend = self.fade.animate_time(&mut self.clip, skeleton, ticks);
        if let (Some(before), Some(after)) = (before, self.clip) {
            for (sequence, from, to) in clip_sound_windows(skeleton, before, after) {
                sounds.push((self.prop_index, sequence, from, to));
            }
        }
    }
}

/// The new sound windows for a clip that moved `before → after`, as
/// `AgentAnimator`'s: `[t0, t1)`; a wrap plays `[t0, end)` then `[loop, t1)`; a
/// clock that did not move, or a clip that changed sequence, plays nothing.
/// Ticks are taken from the sequence window's start.
pub(crate) fn clip_sound_windows(
    skeleton: &Skeleton<'_>,
    before: Clip,
    after: Clip,
) -> Vec<(u32, i32, i32)> {
    let mut out = Vec::new();
    if before.sequence != after.sequence {
        return out;
    }
    let Some(seq) = skeleton.sequence(before.sequence) else {
        return out;
    };
    let rel = |t: i32| t.saturating_sub(seq.start());
    let (t0, t1) = (before.play.tick(), after.play.tick());
    if t1 > t0 {
        out.push((before.sequence, rel(t0), rel(t1)));
    } else if t1 < t0 {
        out.push((before.sequence, rel(t0), rel(seq.end())));
        out.push((before.sequence, rel(seq.loop_point()), rel(t1)));
    }
    out
}

/// How one instance is treated this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    /// Nothing about it changes.
    Keep,
    /// Culled: the clock pauses and the last pose stays.
    Pause,
    /// Pose it (a moving instance's clock advances first, once posed).
    Pose,
}

/// The per-instance rule. `changes`: the instance moves, or is a billboard
/// and the view changed. A never-posed instance is posed whatever else holds;
/// a still one is posed once.
fn schedule(posed: bool, changes: bool, visible: bool) -> Action {
    if posed && !changes {
        Action::Keep
    } else if posed && !visible {
        Action::Pause
    } else {
        Action::Pose
    }
}

/// The view after a frame looking along `direction`: the bases of `direction`,
/// or the previous ones when the camera is straight up or down. Returns whether
/// the bases changed.
fn next_view(
    previous: Option<ViewBases>,
    direction: Option<[f32; 3]>,
) -> (Option<ViewBases>, bool) {
    match direction.and_then(ViewBases::from_direction) {
        Some(view) => (Some(view), previous != Some(view)),
        None => (previous, false),
    }
}

/// The headless prime's 60 Hz steps over `seconds`: whole frames, then the
/// partial last one, counted rather than subtracted (OURS: past 2^19 s an f32
/// remainder no longer shrinks by a frame, and the catch-up never ended).
pub(crate) fn prime_steps(seconds: f32) -> impl ExactSizeIterator<Item = f32> {
    /// Frames per second.
    const RATE: f64 = 60.0;
    let total = f64::from(seconds.max(0.0));
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a non-negative frame count, saturating at u32::MAX (NaN gives 0)"
    )]
    let frames = (total * RATE).ceil() as u32;
    #[allow(clippy::cast_possible_truncation, reason = "at most one frame")]
    let step = move |k: u32| (total - f64::from(k) / RATE).clamp(0.0, 1.0 / RATE) as f32;
    (0..frames).map(step)
}

/// The jittered tick step of one prop on one frame (`dt * jitter * 100000`,
/// truncated).
pub(crate) fn frame_ticks(dt: f32, frame: u64, prop_index: usize) -> i32 {
    let ticks = seconds_to_ticks(dt * prop_jitter(frame, prop_index));
    i32::try_from(ticks).unwrap_or(if ticks < 0 { i32::MIN } else { i32::MAX })
}

/// One instance's tick step: [`frame_ticks`], or with `steady` the frame's
/// own `dt` (`dt * 100000`, truncated; only props are jittered).
pub(crate) fn step_ticks(steady: bool, dt: f32, frame: u64, prop_index: usize) -> i32 {
    if steady {
        let ticks = seconds_to_ticks(dt);
        return i32::try_from(ticks).unwrap_or(if ticks < 0 { i32::MIN } else { i32::MAX });
    }
    frame_ticks(dt, frame, prop_index)
}

/// The placement `bake_instance` applies, as a matrix:
/// `world = position + scale * R v`, `R`'s columns from
/// `map_content::geometry::prop_rotation`. Row `r` is `(s R[0][r], s R[1][r], s R[2][r], p[r])`.
#[must_use]
pub fn instance_root(prop: &PropInstance) -> PoseMatrix {
    let rotation = crate::map_content::geometry::prop_rotation(prop);
    let s = prop.scale;
    let row = |r: usize| -> [f32; 4] {
        let at = |c: usize| {
            rotation
                .get(c)
                .and_then(|column| column.get(r))
                .copied()
                .unwrap_or(0.0)
        };
        [
            s * at(0),
            s * at(1),
            s * at(2),
            prop.position.get(r).copied().unwrap_or(0.0),
        ]
    };
    PoseMatrix {
        rows: [row(0), row(1), row(2)],
    }
}

/// Grows `min..max` to hold `lo..hi`.
fn grow(min: &mut [f32; 3], max: &mut [f32; 3], lo: [f32; 3], hi: [f32; 3]) {
    for ((m, x), (l, h)) in min
        .iter_mut()
        .zip(max.iter_mut())
        .zip(lo.into_iter().zip(hi))
    {
        *m = m.min(l);
        *x = x.max(h);
    }
}

fn read_f32(bytes: &[u8], at: usize) -> Option<f32> {
    let word = bytes.get(at..at.checked_add(4)?)?;
    Some(f32::from_le_bytes(word.try_into().ok()?))
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let word = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(word.try_into().ok()?))
}

/// Each group's model-space box over `vertices`. The group index is the
/// vertex's `u32` at `group_offset` (`gr_fvf` bit 1), **clamped to the last
/// group** exactly as `mesh.vert` clamps it; a geoset with no group field is
/// all group 0.
fn group_boxes(desc: &MeshDesc, vertices: &[u8], group_count: u32) -> Vec<Option<Bounds>> {
    let layout = (
        usize::from(desc.stride.get()),
        usize::from(desc.position_offset),
        desc.group_offset.map(|o| usize::from(o.get())),
    );
    group_boxes_in(layout, vertices, group_count)
}

/// [`group_boxes`] over `(stride, position offset, group offset)`.
fn group_boxes_in(
    (stride, position_at, group_at): (usize, usize, Option<usize>),
    vertices: &[u8],
    group_count: u32,
) -> Vec<Option<Bounds>> {
    let count = usize::try_from(group_count).unwrap_or(0).max(1);
    let mut boxes: Vec<Option<Bounds>> = vec![None; count];
    if stride == 0 {
        return boxes;
    }
    let last = count.saturating_sub(1);
    for vertex in vertices.chunks_exact(stride) {
        let (Some(x), Some(y), Some(z)) = (
            read_f32(vertex, position_at),
            read_f32(vertex, position_at.saturating_add(4)),
            read_f32(vertex, position_at.saturating_add(8)),
        ) else {
            continue;
        };
        if !(x.is_finite() && y.is_finite() && z.is_finite()) {
            continue;
        }
        let group = group_at
            .and_then(|at| read_u32(vertex, at))
            .map_or(0, |g| usize::try_from(g).unwrap_or(usize::MAX))
            .min(last);
        if let Some(slot) = boxes.get_mut(group) {
            let p = [x, y, z];
            match slot {
                Some((lo, hi)) => grow(lo, hi, p, p),
                None => *slot = Some((p, p)),
            }
        }
    }
    boxes
}

/// The world box of a part under `palette`: each group's box, its eight
/// corners through that group's matrix.
fn posed_box(boxes: &[Option<Bounds>], palette: &[PaletteRows]) -> Option<Bounds> {
    let mut out: Option<Bounds> = None;
    for (g, held) in boxes.iter().enumerate() {
        let Some((lo, hi)) = held else { continue };
        let Some(rows) = palette.get(g).or_else(|| palette.last()) else {
            continue;
        };
        let matrix = PoseMatrix { rows: *rows };
        for x in [lo[0], hi[0]] {
            for y in [lo[1], hi[1]] {
                for z in [lo[2], hi[2]] {
                    let p = matrix.transform_point([x, y, z]);
                    match out.as_mut() {
                        Some((min, max)) => grow(min, max, p, p),
                        None => out = Some((p, p)),
                    }
                }
            }
        }
    }
    out
}

fn same(a: &[PoseMatrix], b: &[PoseMatrix]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.rows
                .iter()
                .flatten()
                .zip(y.rows.iter().flatten())
                .all(|(p, q)| (p - q).abs() <= MOTION_EPS * (1.0 + q.abs()))
        })
}

/// Why a model is posed per frame, or `None` to keep baking it.
///
/// `billboard`: a transform sets bit 30/31. `moves`: sequence 0's pose changes
/// at one of [`MOTION_SAMPLES`] ticks across its window. And a model whose
/// sequence 0 **starts** away from the identity -- the baked draw -- is posed
/// once, because the bake draws a pose the client never shows. A `tagged` model
/// (a prop the server may set a sequence on) is posed whatever else
/// holds. `moves` also holds for a model whose sequence-0 visibility tracks show or
/// hide a submodel after its start ([`vis_moves`]): its clock runs
/// so its visibility tracks can step.
fn classify(
    skeleton: &Skeleton<'_>,
    groups: &[GroupTable],
    tagged: bool,
    vis: Option<&VisObjectLists>,
) -> Option<(Option<SequencePlayback>, bool, bool)> {
    let rest = Pose::rest(skeleton).ok()?;
    let playback = SequencePlayback::default_for_prop(skeleton);
    // A billboard counts only if a drawn group follows it.
    let billboard = rest.billboard_count() > 0 && {
        let tick = playback.map_or(i32::MIN, |play| play.tick());
        let palettes = |direction: [f32; 3]| -> Option<Vec<Vec<PoseMatrix>>> {
            let view = ViewBases::from_direction(direction)?;
            let pose =
                Pose::at_tick_viewed(skeleton, tick, PoseMatrix::IDENTITY, Some(&view)).ok()?;
            groups
                .iter()
                .map(|g| group_palette(g, &pose).ok())
                .collect()
        };
        match (palettes([1.0, 0.0, 0.3]), palettes([0.0, 1.0, 0.3])) {
            (Some(a), Some(b)) => a.iter().zip(&b).any(|(p, q)| !same(p, q)),
            _ => false,
        }
    };
    let start = match playback {
        Some(play) => Pose::at_sequence(skeleton, &play).ok()?,
        None => rest,
    };
    // Every part's groups must resolve, or the model stays baked.
    for table in groups {
        group_palette(table, &start).ok()?;
    }
    let off_identity = start
        .palette()
        .iter()
        .any(|m| !same(&[*m], &[PoseMatrix::IDENTITY]));
    let mut moves = false;
    if let (Some(_), Some(sequence)) = (playback, skeleton.sequence(0)) {
        let (from, to) = (i64::from(sequence.start()), i64::from(sequence.end()));
        let span = to.saturating_sub(from);
        for k in 1..MOTION_SAMPLES {
            let step = span
                .saturating_mul(i64::from(k))
                .checked_div(i64::from(MOTION_SAMPLES))
                .unwrap_or(0);
            let Ok(tick) = i32::try_from(from.saturating_add(step)) else {
                continue;
            };
            let Ok(pose) = Pose::at_tick(skeleton, tick) else {
                continue;
            };
            if !same(pose.palette(), start.palette()) {
                moves = true;
                break;
            }
        }
    }
    let moves = moves || vis_moves(skeleton, vis, playback);
    (billboard || moves || off_identity || tagged).then_some((playback, moves, billboard))
}

/// Whether sequence 0's visibility tracks show or hide a submodel (kinds 0
/// / 5) at some key time after the sequence's start and up to its end: the
/// latch stepped at the start (the load-time default, `vis::default_state`),
/// then at every key time in `(start, end]` in order. Between keys the
/// tracks' state holds (`VisTrack::key_index`), so these steps see every
/// change a per-frame step would. `false` with no lists, no tracks, no playback
/// or no sequence 0.
fn vis_moves(
    skeleton: &Skeleton<'_>,
    vis: Option<&VisObjectLists>,
    playback: Option<SequencePlayback>,
) -> bool {
    let (Some(lists), Some(_), Some(sequence)) = (vis, playback, skeleton.sequence(0)) else {
        return false;
    };
    let Ok(tracks) = VisTracks::parse(skeleton.vis_track_bytes(), skeleton.vis_track_count())
    else {
        return false;
    };
    let (start, end) = (sequence.start(), sequence.end());
    let mut times: Vec<i32> = tracks
        .tracks
        .iter()
        .flat_map(|track| (0..track.key_count()).filter_map(|i| track.key(i)))
        .filter(|&key| key > start && key <= end)
        .collect();
    times.sort_unstable();
    times.dedup();
    let submodel = |track: usize| {
        lists
            .lists
            .get(track)
            .is_some_and(|list| list.iter().any(|o| o.kind() == VisObjectKind::Submodel))
    };
    let mut latch = VisLatch::default();
    latch.step(&tracks, start, |_, _| {});
    let mut moved = false;
    for t in times {
        latch.step(&tracks, t, |track, _| moved = moved || submodel(track));
        if moved {
            break;
        }
    }
    moved
}

impl PropAnimation {
    /// The pregame scene's models, each animated by the frame's own `dt`, so no
    /// clock is jittered ([`step_ticks`]).
    #[must_use]
    pub(crate) fn scene() -> Self {
        Self {
            steady: true,
            ..Self::default()
        }
    }

    /// Registers one decoded model. `parts` are its geosets as
    /// `load_model_parts_with` appended them, `rig` what it kept beside them,
    /// and `first_template` where the caller will append their template copies.
    ///
    /// `None` when the model stays baked: no skeleton, a group table count that
    /// disagrees with the parts, a hierarchy that will not walk, an
    /// unresolved group, or a model that is still, off no billboard, at the
    /// identity and not `tagged` (a tagged prop places it).
    pub(crate) fn add_model(
        &mut self,
        model_id: u32,
        parts: &[GeometryPart],
        rig: ModelRig,
        (first_template, tagged): (usize, bool),
    ) -> Option<usize> {
        let bytes: Arc<[u8]> = rig.skeleton?.into();
        // A prop is one file.
        let vis = rig
            .vis
            .into_iter()
            .map(|file| file.lists)
            .find(|lists| !lists.lists.is_empty());
        if rig.groups.len() != parts.len() || parts.is_empty() {
            return None;
        }
        let skeleton = SkeletonData::parse(bytes).ok()?;
        let (playback, moves, billboard) =
            classify(&skeleton.skeleton(), &rig.groups, tagged, vis.as_ref())?;
        let parts = parts
            .iter()
            .zip(rig.groups)
            .map(|(part, groups)| ModelPart {
                geoset: part.geoset,
                boxes: group_boxes(&part.desc, &part.vertices, groups.group_count()),
                groups,
            })
            .collect();
        let at = self.models.len();
        self.by_id.insert(model_id, at);
        self.models.push(AnimatedModel {
            model_id,
            skeleton,
            parts,
            first_template,
            playback,
            moves,
            billboard,
            instances: Vec::new(),
            vis,
            default_hidden: rig.default_hidden,
        });
        Some(at)
    }

    /// Whether `model_id` is posed here ([`Self::add_model`] kept it): its
    /// instances are placed unbaked.
    pub(crate) fn poses(&self, model_id: u32) -> bool {
        self.by_id.contains_key(&model_id)
    }

    /// Places `prop` if its model is posed here, growing `bounds` (the props'
    /// world box) by it. `false`: the model bakes.
    pub(crate) fn place(
        &mut self,
        model_id: u32,
        prop_index: usize,
        prop: &PropInstance,
        (min, max): (&mut [f32; 3], &mut [f32; 3]),
    ) -> bool {
        let Some(&model) = self.by_id.get(&model_id) else {
            return false;
        };
        let (lo, hi) = self.add_instance(model, prop_index, (instance_root(prop), prop.position));
        grow(min, max, lo, hi);
        true
    }

    /// Places one instance of `model_id` at `root` (a pregame scene
    /// model, at the identity). `false`: the model bakes.
    pub(crate) fn place_root(
        &mut self,
        model_id: u32,
        prop_index: usize,
        root: PoseMatrix,
    ) -> bool {
        let Some(&model) = self.by_id.get(&model_id) else {
            return false;
        };
        let position = root.rows.map(|row| row[3]);
        let _ = self.add_instance(model, prop_index, (root, position));
        true
    }

    /// Places one instance of `model` at `root` (its origin `position`) and
    /// poses it at its start (no view yet). Returns its world box, for the
    /// props' bounds.
    fn add_instance(
        &mut self,
        model: usize,
        prop_index: usize,
        (root, position): (PoseMatrix, [f32; 3]),
    ) -> Bounds {
        let origin = (position, position);
        let Some(held) = self.models.get_mut(model) else {
            return origin;
        };
        let at = self.instances.len();
        held.instances.push(at);
        let skeleton = held.skeleton.skeleton();
        // A one-frame sequence 0 is held at its tick, as `set_animation`
        // holds one, posed at its start. It is also what a server sequence fades out
        // from.
        let play = held.playback.or_else(|| {
            skeleton
                .sequence(PROP_DEFAULT_SEQUENCE)
                .and_then(SequencePlayback::hold)
        });
        let mut instance = AnimatedInstance {
            model,
            prop_index,
            root,
            clip: play.map(|play| Clip {
                sequence: PROP_DEFAULT_SEQUENCE,
                flags: PROP_DEFAULT_FLAGS,
                play,
            }),
            fade: CrossFade::default(),
            blend: 0.0,
            set: false,
            palettes: vec![Vec::new(); held.parts.len()],
            bounds: vec![origin; held.parts.len()],
            union: origin,
            posed: false,
            vis: VisLatch::default(),
            vis_hidden: std::collections::BTreeSet::new(),
            overridden: SequenceOverride::Default,
            server: None,
            idle: false,
        };
        pose_instance(&skeleton, held, &mut instance, None);
        let union = instance.union;
        self.by_prop
            .entry(instance.prop_index)
            .or_insert(self.instances.len());
        self.instances.push(instance);
        union
    }

    /// The map's section-4 tags, `(tag, map prop index)` in file order: each
    /// tag names the instance placing that prop, when one is posed here. The
    /// first record of a tag keeps it.
    pub(crate) fn set_tags(&mut self, tags: &[(u16, usize)]) {
        let by_prop: std::collections::BTreeMap<usize, usize> = self
            .instances
            .iter()
            .enumerate()
            .map(|(at, instance)| (instance.prop_index, at))
            .collect();
        for &(tag, prop) in tags {
            if let Some(&at) = by_prop.get(&prop) {
                self.tags.entry(tag).or_insert(at);
            }
        }
    }

    /// The tags whose instance is posed here, with that instance.
    #[must_use]
    pub fn tagged(&self) -> Vec<(u16, usize)> {
        self.tags.iter().map(|(&tag, &at)| (tag, at)).collect()
    }

    /// The server's `(tag, sequence, flags)`: the tagged instance plays its
    /// model's sequence with id `sequence`, else the table's first, from its start
    /// or end under `flags`, restarted even when it was already playing. `false`:
    /// no instance has the tag, or its model has no playable sequence.
    ///
    /// A one-frame clip holds its frame ([`SequencePlayback::hold`]).
    ///
    /// The install goes through the instance's cross-fade: unless `flags` holds
    /// `SEQUENCE_FLAG_NO_CROSSFADE` (`2`), the clip playing fades out over 0.2
    /// s as the next [`PropAnimation::update`]s advance it.
    ///
    /// A per-instance override ([`PropAnimation::set_override`])
    /// other than [`SequenceOverride::Default`] keeps it from playing; it is
    /// remembered and plays once the override goes back to the default.
    pub fn set_animation(&mut self, tag: u16, sequence: u32, flags: u32) -> bool {
        let Some(&at) = self.tags.get(&tag) else {
            return false;
        };
        let Some(instance) = self.instances.get_mut(at) else {
            return false;
        };
        instance.server = Some((sequence, flags));
        instance.idle = false;
        if instance.overridden != SequenceOverride::Default {
            return self.sequence_ids(at).contains(&sequence);
        }
        self.install(at, sequence, flags)
    }

    /// Sets sequence `(id, flags)` on instance `at`: its model's sequence with id
    /// `sequence`, else the table's first, through its cross-fade
    /// ([`PropAnimation::set_animation`]'s docs). `false`: the model has no playable
    /// sequence.
    fn install(&mut self, at: usize, sequence: u32, flags: u32) -> bool {
        let ids = self.sequence_ids(at);
        let Some(instance) = self.instances.get_mut(at) else {
            return false;
        };
        let Some(model) = self.models.get(instance.model) else {
            return false;
        };
        let skeleton = model.skeleton.skeleton();
        let Some((index, play)) = crate::agent_model::link::link_sequence(&ids, Some(sequence))
            .and_then(|i| u32::try_from(i).ok())
            .and_then(|i| {
                let s = skeleton.sequence(i)?;
                let play =
                    SequencePlayback::start(s, flags).or_else(|| SequencePlayback::hold(s))?;
                Some((i, play))
            })
        else {
            return false;
        };
        let clip = Clip {
            sequence: index,
            flags,
            play,
        };
        instance.fade.set_sequence(&mut instance.clip, clip);
        // Until the next step, the frame drawn is the one before.
        instance.blend = instance.fade.weight_now();
        instance.set = true;
        true
    }

    /// Every tagged instance no sequence was set on plays its model's
    /// [`GADGET_IDLE_ANIMATION`] sequence, looping, with no cross-fade from
    /// the default it was posed in; a model without that sequence keeps its
    /// default. Returns how many were set. For a map with no server (the
    /// offline viewer): a server's `270` replaces it as it would any sequence.
    ///
    /// An instance the server set, or one with a per-instance
    /// override, is left alone ([`PropAnimation::set_override`]).
    pub fn play_idle(&mut self) -> usize {
        let Some(&idle) = PROP_ANIMATIONS.get(GADGET_IDLE_ANIMATION) else {
            return 0;
        };
        let tags: Vec<(u16, usize)> = self.tagged();
        let mut played = 0_usize;
        for (_, at) in tags {
            let free = self.instances.get(at).is_some_and(|i| {
                i.server.is_none() && i.overridden == SequenceOverride::Default && !i.idle
            });
            if free
                && self.sequence_ids(at).contains(&idle)
                && self.install(at, idle, eden_assets::model::SEQUENCE_FLAG_NO_CROSSFADE)
            {
                if let Some(instance) = self.instances.get_mut(at) {
                    instance.idle = true;
                }
                played = played.saturating_add(1);
            }
        }
        played
    }

    /// (OURS, the explorer's offline-idle switch off): every
    /// instance [`PropAnimation::play_idle`] set goes back to its model's
    /// first sequence (the client's unset prop sequence), with no cross-fade.
    /// Returns how many went back.
    pub fn drop_idle(&mut self) -> usize {
        let mut dropped = 0_usize;
        for at in 0..self.instances.len() {
            let idle = self
                .instances
                .get(at)
                .is_some_and(|i| i.idle && i.overridden == SequenceOverride::Default);
            if idle && self.install_first(at) {
                if let Some(instance) = self.instances.get_mut(at) {
                    instance.idle = false;
                }
                dropped = dropped.saturating_add(1);
            }
        }
        dropped
    }

    /// Instance `at` plays its model's first sequence, with no cross-fade.
    fn install_first(&mut self, at: usize) -> bool {
        self.sequence_ids(at).first().copied().is_some_and(|first| {
            self.install(at, first, eden_assets::model::SEQUENCE_FLAG_NO_CROSSFADE)
        })
    }

    /// (OURS, the explorer): instance `at` plays what `with`
    /// says, over the global rule; `idle_on` is the offline-idle switch,
    /// which [`SequenceOverride::Default`] goes back to when the server has
    /// set nothing. `false`: no such instance, or its model cannot play it.
    pub fn set_override(&mut self, at: usize, with: SequenceOverride, idle_on: bool) -> bool {
        let Some(instance) = self.instances.get_mut(at) else {
            return false;
        };
        instance.overridden = with;
        instance.idle = false;
        let flags = eden_assets::model::SEQUENCE_FLAG_NO_CROSSFADE;
        let idle_id = PROP_ANIMATIONS.get(GADGET_IDLE_ANIMATION).copied();
        match with {
            SequenceOverride::Default => {
                let server = instance.server;
                if let Some((sequence, server_flags)) = server {
                    self.install(at, sequence, server_flags)
                } else {
                    let tagged = self.tags.values().any(|&t| t == at);
                    let has_idle =
                        idle_id.is_some_and(|idle| self.sequence_ids(at).contains(&idle));
                    match idle_id {
                        Some(idle) if idle_on && tagged && has_idle => {
                            let played = self.install(at, idle, flags);
                            if let Some(instance) = self.instances.get_mut(at) {
                                instance.idle = played;
                            }
                            played
                        }
                        _ => self.install_first(at),
                    }
                }
            }
            SequenceOverride::Idle => idle_id.is_some_and(|idle| {
                self.sequence_ids(at).contains(&idle) && self.install(at, idle, flags)
            }),
            SequenceOverride::Sequence0 => self.install_first(at),
            SequenceOverride::Sequence(id) => self.install(at, id, flags),
            SequenceOverride::Frozen(tick) => self.with_clip(at, |clip| {
                clip.flags |= eden_assets::model::SEQUENCE_FLAG_FROZEN;
                clip.play = clip.play.at_time(tick);
            }),
        }
    }

    /// Instance `at`'s playing clip as a timeline; `None` with
    /// no such instance or no clip.
    #[must_use]
    pub fn timeline(&self, at: usize) -> Option<SequenceTimeline> {
        let clip = self.instances.get(at)?.clip?;
        let (start, end) = clip.play.window();
        Some(SequenceTimeline {
            start,
            end,
            loop_point: clip.play.loop_point(),
            time: clip.play.tick(),
            once: clip.flags & eden_assets::model::SEQUENCE_FLAG_ONE_SHOT != 0,
            paused: clip.flags & eden_assets::model::SEQUENCE_FLAG_FROZEN != 0,
        })
    }

    /// Instance `at`'s clip plays once and holds its last frame
    /// (`once`), or loops from its intro into its loop point. `false` with no
    /// such instance or no clip.
    pub fn set_once(&mut self, at: usize, once: bool) -> bool {
        self.set_clip_flag(at, eden_assets::model::SEQUENCE_FLAG_ONE_SHOT, once)
    }

    /// Holds (`paused`) or resumes instance `at`'s clock where
    /// it stands. `false` with no such instance or no clip.
    pub fn set_paused(&mut self, at: usize, paused: bool) -> bool {
        self.set_clip_flag(at, eden_assets::model::SEQUENCE_FLAG_FROZEN, paused)
    }

    /// Instance `at`'s clip moved to `tick`, clamped into its
    /// `[start, end]`, paused or playing. `false` with no such instance or no
    /// clip.
    pub fn seek(&mut self, at: usize, tick: i32) -> bool {
        self.with_clip(at, |clip| clip.play = clip.play.at_time(tick))
    }

    /// [`Self::with_clip`] setting or clearing `flag`.
    fn set_clip_flag(&mut self, at: usize, flag: u32, on: bool) -> bool {
        self.with_clip(at, |clip| {
            if on {
                clip.flags |= flag;
            } else {
                clip.flags &= !flag;
            }
        })
    }

    /// `edit` on instance `at`'s clip; its clock then runs (and poses) every
    /// frame, as a server-set one does.
    fn with_clip(&mut self, at: usize, edit: impl FnOnce(&mut Clip)) -> bool {
        let Some(instance) = self.instances.get_mut(at) else {
            return false;
        };
        let Some(clip) = instance.clip.as_mut() else {
            return false;
        };
        edit(clip);
        instance.set = true;
        true
    }

    /// (the triage capture): instance `at`'s playing sequence,
    /// `(table index, id)`, and where it came from.
    #[must_use]
    pub fn playing(&self, at: usize) -> Option<((u32, Option<u32>), SequenceSource)> {
        let held = self.instances.get(at)?;
        let clip = held.clip?;
        let id = self
            .sequence_ids(at)
            .get(usize::try_from(clip.sequence).ok()?)
            .copied();
        let source = if held.overridden != SequenceOverride::Default {
            SequenceSource::Override(held.overridden)
        } else if held.server.is_some() {
            SequenceSource::Server
        } else if held.idle {
            SequenceSource::OfflineIdle
        } else {
            SequenceSource::FirstRow
        };
        Some(((clip.sequence, id), source))
    }

    /// (the triage capture): the visibility track (its object
    /// list's index) that hides geoset `geoset` of instance `at` now, the
    /// first if several; `None` when none does (or the instance has no lists).
    #[must_use]
    pub fn hiding_track(&self, at: usize, geoset: u32) -> Option<usize> {
        let held = self.instances.get(at)?;
        let lists = self.models.get(held.model)?.vis.as_ref()?;
        lists.lists.iter().enumerate().find_map(|(i, list)| {
            let names = list
                .iter()
                .any(|o| o.kind() == VisObjectKind::Submodel && o.index == geoset);
            (names && !held.vis.shows(i)).then_some(i)
        })
    }

    /// The posed instance placing map prop `prop_index`, if it is posed.
    #[must_use]
    pub fn instance_of_prop(&self, prop_index: usize) -> Option<usize> {
        self.by_prop.get(&prop_index).copied()
    }

    /// What instance `at` plays now, for the explorer.
    #[must_use]
    pub fn instance_state(&self, at: usize) -> Option<InstanceState> {
        let held = self.instances.get(at)?;
        let model = self.models.get(held.model)?;
        let skeleton = model.skeleton.skeleton();
        let sequences: Vec<_> = (0..skeleton.sequence_count())
            .filter_map(|i| skeleton.sequence(i))
            .map(|s| (s.id(), s.start(), s.end()))
            .collect();
        let clip = held.clip;
        Some(InstanceState {
            model_id: model.model_id,
            prop_index: held.prop_index,
            tag: self
                .tags
                .iter()
                .find(|&(_, &t)| t == at)
                .map(|(&tag, _)| tag),
            sequence_index: clip.map(|c| c.sequence),
            sequence_id: clip.and_then(|c| {
                sequences
                    .get(usize::try_from(c.sequence).ok()?)
                    .map(|&(id, _, _)| id)
            }),
            tick: clip.map(|c| c.play.tick()),
            flags: clip.map_or(0, |c| c.flags),
            sequences,
            geosets: model.parts.iter().map(|p| p.geoset).collect(),
            hidden_geosets: held.vis_hidden.clone(),
            vis_runs: model.vis.is_some() && (held.set || model.moves),
            overridden: held.overridden,
            server: held.server,
            idle: held.idle,
        })
    }

    /// Instance `instance`'s model's sequence ids, in table order.
    #[must_use]
    pub fn sequence_ids(&self, instance: usize) -> Vec<u32> {
        let Some(model) = self
            .instances
            .get(instance)
            .and_then(|i| self.models.get(i.model))
        else {
            return Vec::new();
        };
        let skeleton = model.skeleton.skeleton();
        (0..skeleton.sequence_count())
            .filter_map(|i| skeleton.sequence(i).map(eden_assets::model::Sequence::id))
            .collect()
    }

    /// (the triage capture): instance `instance`'s model's
    /// sequences in table order, `(id, start, end, animation file)`.
    #[must_use]
    pub fn sequence_table(&self, instance: usize) -> Vec<(u32, i32, i32, u8)> {
        let Some(model) = self
            .instances
            .get(instance)
            .and_then(|i| self.models.get(i.model))
        else {
            return Vec::new();
        };
        let skeleton = model.skeleton.skeleton();
        (0..skeleton.sequence_count())
            .filter_map(|i| skeleton.sequence(i))
            .map(|s| (s.id(), s.start(), s.end(), s.animation_file()))
            .collect()
    }

    /// Placed instances posed here.
    #[must_use]
    pub fn instance_count(&self) -> usize {
        self.instances.len()
    }

    /// Whether nothing is posed per frame.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.instances.is_empty()
    }

    /// Distinct models posed per frame.
    #[must_use]
    pub fn model_count(&self) -> usize {
        self.models.len()
    }

    /// `(moving, billboard)` instance counts.
    #[must_use]
    pub fn census(&self) -> (usize, usize) {
        let count = |f: fn(&AnimatedModel) -> bool| {
            self.instances
                .iter()
                .filter(|i| self.models.get(i.model).is_some_and(f))
                .count()
        };
        (count(|m| m.moves), count(|m| m.billboard))
    }

    /// Whether any instance changes from frame to frame (moves, or is a
    /// billboard): the window must keep repainting.
    #[must_use]
    pub fn animates(&self) -> bool {
        self.models
            .iter()
            .any(|m| (m.moves || m.billboard) && !m.instances.is_empty())
            || self.instances.iter().any(|i| i.set)
    }

    /// The template part indices (into `MapProps::part`) instance `instance`
    /// draws, and whether it is its model's **first** instance -- the one the
    /// templates' own uploads are for; every other instance draws a copy.
    #[must_use]
    pub fn instance_parts(&self, instance: usize) -> Option<(std::ops::Range<usize>, bool)> {
        let held = self.instances.get(instance)?;
        let model = self.models.get(held.model)?;
        let end = model.first_template.checked_add(model.parts.len())?;
        Some((
            model.first_template..end,
            model.instances.first() == Some(&instance),
        ))
    }

    /// The map prop index instance `instance` places (its jitter phase).
    #[must_use]
    pub fn prop_index(&self, instance: usize) -> Option<usize> {
        self.instances.get(instance).map(|i| i.prop_index)
    }

    /// Instance `instance`'s sequence time when its clock runs
    /// here, i.e. its model moves or the server set its sequence; `None`
    /// otherwise (a still or billboard-only model is not advanced here,
    /// `crate::uv_clock` keeps its time).
    #[must_use]
    pub fn moving_tick(&self, instance: usize) -> Option<i32> {
        let held = self.instances.get(instance)?;
        let moves = self.models.get(held.model)?.moves || held.set;
        held.clip.filter(|_| moves).map(|clip| clip.play.tick())
    }

    /// The model file id instance `instance` places.
    #[must_use]
    pub fn model_id(&self, instance: usize) -> Option<u32> {
        let held = self.instances.get(instance)?;
        self.models.get(held.model).map(|m| m.model_id)
    }

    /// Whether part `part` of instance `instance` is hidden by its model's
    /// visibility tracks at the instance's sequence time, stepped every frame the instance's
    /// clock runs (its model moves, its sequence-0 tracks change, or a sequence is set on it);
    /// `None` for an instance whose clock does not run (the load-time default state,
    /// `vis::default_state`, decides), for a model with no visibility lists, and for a part
    /// that is no submodel. A geoset that state hides is decoded (a set sequence may show it)
    /// and is `Some(true)` while the clock does not run.
    #[must_use]
    pub fn part_hidden(&self, instance: usize, part: usize) -> Option<bool> {
        let held = self.instances.get(instance)?;
        let model = self.models.get(held.model)?;
        let geoset = model.parts.get(part)?.geoset;
        if geoset == crate::geometry::cloth_part::CLOTH_GEOSET {
            return None;
        }
        if model.vis.is_none() || !(held.set || model.moves) {
            return model.default_hidden.contains(&geoset).then_some(true);
        }
        Some(held.vis_hidden.contains(&geoset))
    }

    /// Part `part` of instance `instance`: its current palette, one matrix per
    /// group in group order, and its world box.
    #[must_use]
    pub fn part_pose(&self, instance: usize, part: usize) -> Option<(&[PaletteRows], Bounds)> {
        let held = self.instances.get(instance)?;
        Some((held.palettes.get(part)?.as_slice(), *held.bounds.get(part)?))
    }

    /// The instance's origin (its root's translation).
    #[must_use]
    pub fn instance_position(&self, instance: usize) -> Option<[f32; 3]> {
        self.instances
            .get(instance)
            .map(|i| i.root.rows.map(|row| row[3]))
    }

    /// The instance's placement.
    #[must_use]
    pub fn instance_root(&self, instance: usize) -> Option<&PoseMatrix> {
        self.instances.get(instance).map(|i| &i.root)
    }

    /// The instance's union box over its parts, as last posed.
    #[must_use]
    pub fn instance_bounds(&self, instance: usize) -> Option<Bounds> {
        self.instances.get(instance).map(|i| i.union)
    }

    /// The last [`PropAnimation::update`]'s (or
    /// [`PropAnimation::prime`]'s) new sound windows, `(map prop index,
    /// sequence index, from, to)` in ticks after the sequence window's start:
    /// each posed instance whose clock ran (a culled one pauses), on the clip
    /// it plays (the server's `270`, the offline idle, the explorer's override,
    /// else the first sequence).
    #[must_use]
    pub fn sound_windows(&self) -> &[(usize, u32, i32, i32)] {
        &self.sound_windows
    }

    /// Advances every clock by `seconds` in 60 Hz frames, with the jitter,
    /// culling nothing, and marks every instance for a re-pose. The headless
    /// shot's `EDEN_ANIM_T`.
    pub fn prime(&mut self, seconds: f32) {
        self.sound_windows.clear();
        for dt in prime_steps(seconds) {
            let frame = self.frame;
            self.frame = self.frame.wrapping_add(1);
            let steady = self.steady;
            // The rig's clock on the same frames.
            if let Some(flock) = self.birds.as_mut() {
                flock.advance(step_ticks(steady, dt, frame, 0));
            }
            for model in &self.models {
                let skeleton = model.skeleton.skeleton();
                for &at in &model.instances {
                    let Some(instance) = self.instances.get_mut(at) else {
                        continue;
                    };
                    if instance.set || model.moves {
                        instance.animate_time(
                            &skeleton,
                            step_ticks(steady, dt, frame, instance.prop_index),
                            &mut self.sound_windows,
                        );
                    }
                }
            }
        }
        // Every bird at the primed rig's points.
        self.place_birds();
        for instance in &mut self.instances {
            instance.posed = false;
        }
    }

    /// One frame: advance and pose every instance that needs it, and hand each
    /// posed part to `emit(instance, part, palette, bounds)`. `kept(map prop
    /// index)` says whether the instance's prop is in the client's working
    /// set this frame; one out of it keeps its pose and its clock.
    pub fn update(
        &mut self,
        step: FrameStep,
        kept: impl FnMut(usize) -> bool,
        emit: impl FnMut(usize, usize, &[PaletteRows], Bounds),
    ) -> UpdateStats {
        let mut stats = self.pose_on(step, kept, None);
        stats.parts = self.emit_posed(emit);
        stats
    }

    /// [`PropAnimation::update`]'s poses without the hand-out:
    /// the schedule, the clocks and their sound windows in
    /// order on the calling thread, then each scheduled instance's
    /// visibility step and pose on `workers` (an instance's own state, its
    /// model's read-only, so the result does not depend on the threads).
    /// [`PropAnimation::emit_posed`] hands the palettes out in the order
    /// [`PropAnimation::update`] does; `parts` is 0 here.
    pub fn pose_on(
        &mut self,
        step: FrameStep,
        mut kept: impl FnMut(usize) -> bool,
        workers: Option<&dyn crate::agent_model::workers::AgentWorkers>,
    ) -> UpdateStats {
        let (view, view_changed) = next_view(self.view, step.view_direction);
        self.view = view;
        // The birds' rig steps and places them before each bird's own animation
        // below.
        if self.birds.is_some() {
            self.step_birds(step_ticks(self.steady, step.dt, self.frame, 0));
        }
        let frame = self.frame;
        self.frame = self.frame.wrapping_add(1);
        let mut stats = UpdateStats::default();
        let Self {
            models,
            instances,
            sound_windows,
            steady,
            posed,
            ..
        } = self;
        sound_windows.clear();
        posed.clear();
        // Each scheduled model's skeleton, lent from its parse once a frame.
        let mut skeletons: Vec<Option<Skeleton<'_>>> =
            std::iter::repeat_with(|| None).take(models.len()).collect();
        // `(model, instance, moves)` to pose, in model order.
        let mut todo: Vec<(usize, usize, bool)> = Vec::new();
        for (index, model) in models.iter().enumerate() {
            for &at in &model.instances {
                let Some(instance) = instances.get_mut(at) else {
                    continue;
                };
                // `kept` is asked only of a posed instance that would change.
                let moves = model.moves || instance.set;
                let changes = moves || (model.billboard && view_changed);
                let seen = !(instance.posed && changes) || kept(instance.prop_index);
                match schedule(instance.posed, changes, seen) {
                    Action::Keep => continue,
                    Action::Pause => {
                        stats.culled = stats.culled.saturating_add(1);
                        continue;
                    }
                    Action::Pose => {}
                }
                let Some(parsed) = skeletons
                    .get_mut(index)
                    .map(|slot| &*slot.get_or_insert_with(|| model.skeleton.skeleton()))
                else {
                    continue;
                };
                // The clock starts on the frame after the first pose.
                if instance.posed && moves {
                    instance.animate_time(
                        parsed,
                        step_ticks(*steady, step.dt, frame, instance.prop_index),
                        sound_windows,
                    );
                }
                todo.push((index, at, moves));
            }
        }
        // Each scheduled instance once (an index listed twice is posed by
        // its first entry, as the second would pose the same state again).
        let mut slots: Vec<Option<&mut AnimatedInstance>> =
            instances.iter_mut().map(Some).collect();
        let jobs: Vec<(usize, usize, bool, &mut AnimatedInstance, bool)> = todo
            .into_iter()
            .filter_map(|(model, at, moves)| {
                let instance = slots.get_mut(at)?.take()?;
                Some((model, at, moves, instance, false))
            })
            .collect();
        let skeletons = &skeletons;
        let view = view.as_ref();
        let mut jobs = jobs;
        // Eden's threshold: under it the pool's wake costs more than the poses.
        let workers = workers.filter(|_| jobs.len() >= POSE_POOL_MIN);
        crate::agent_model::workers::for_each_mut_on(
            workers,
            jobs.iter_mut().collect::<Vec<_>>(),
            |job| {
                let (model, _, moves, instance, done) = &mut **job;
                let (Some(model_ref), Some(parsed)) = (
                    models.get(*model),
                    skeletons.get(*model).and_then(Option::as_ref),
                ) else {
                    return;
                };
                // The visibility step reads the clock just moved, whether or not the
                // pose below succeeds.
                if *moves {
                    step_vis(parsed, model_ref, instance);
                }
                *done = pose_instance(parsed, model_ref, instance, view);
            },
        );
        for (_, at, _, _, done) in jobs {
            if done {
                stats.posed = stats.posed.saturating_add(1);
                posed.push(at);
            }
        }
        stats
    }

    /// The palettes [`PropAnimation::pose_on`] made, in its order:
    /// `emit(instance, part, palette, bounds)` per part. Returns the parts.
    pub fn emit_posed(&self, mut emit: impl FnMut(usize, usize, &[PaletteRows], Bounds)) -> usize {
        let mut parts = 0_usize;
        for &at in &self.posed {
            let Some(instance) = self.instances.get(at) else {
                continue;
            };
            for (part, (palette, bounds)) in
                instance.palettes.iter().zip(&instance.bounds).enumerate()
            {
                emit(at, part, palette, *bounds);
                parts = parts.saturating_add(1);
            }
        }
        parts
    }
}

/// One visibility step of `instance` at its clip's time: each edge shows or
/// hides its track's submodels (kinds 0 / 5); the other kinds (lights, clouds,
/// emitters, cloths) are not driven here.
fn step_vis(skeleton: &Skeleton<'_>, model: &AnimatedModel, instance: &mut AnimatedInstance) {
    let (Some(lists), Some(clip)) = (model.vis.as_ref(), instance.clip) else {
        return;
    };
    let tracks = VisTracks::each(skeleton.vis_track_bytes(), skeleton.vis_track_count());
    let hidden = &mut instance.vis_hidden;
    instance
        .vis
        .step_each(tracks, clip.play.tick(), |track, shown| {
            for object in lists.lists.get(track).into_iter().flatten() {
                if object.kind() != VisObjectKind::Submodel {
                    continue;
                }
                if shown {
                    hidden.remove(&object.index);
                } else {
                    hidden.insert(object.index);
                }
            }
        });
}

/// Poses `instance` at its clock under its root, billboards turned to `view`.
/// Returns `false` and leaves it untouched when the pose or a group fails.
fn pose_instance(
    skeleton: &Skeleton<'_>,
    model: &AnimatedModel,
    instance: &mut AnimatedInstance,
    view: Option<&ViewBases>,
) -> bool {
    let outgoing = instance
        .fade
        .old()
        .filter(|_| instance.blend != 0.0)
        .map(|old| old.play.tick());
    let pose = match (instance.clip, outgoing) {
        // Every node blends the outgoing clip in at `w` (one skeleton serves
        // both).
        (Some(clip), Some(old)) => {
            let clips = Clips {
                current: (skeleton, clip.play.tick()),
                outgoing: (skeleton, old),
                weight: instance.blend,
            };
            match view {
                Some(view) => blended_pose_viewed(&clips, instance.root, view),
                None => blended_pose_placed(&clips, instance.root),
            }
        }
        (Some(clip), None) => Pose::at_sequence_viewed(skeleton, &clip.play, instance.root, view),
        // No playable sequence 0: the rest pose (first key), `Pose::rest`.
        (None, _) => Pose::at_tick_viewed(skeleton, i32::MIN, instance.root, view),
    };
    let Ok(pose) = pose else { return false };
    let mut palettes = Vec::with_capacity(model.parts.len());
    for part in &model.parts {
        let Ok(palette) = group_palette(&part.groups, &pose) else {
            return false;
        };
        palettes.push(palette);
    }
    let mut union: Option<Bounds> = None;
    for (k, (part, palette)) in model.parts.iter().zip(palettes).enumerate() {
        let (Some(slot), Some(bounds)) = (instance.palettes.get_mut(k), instance.bounds.get_mut(k))
        else {
            continue;
        };
        slot.clear();
        slot.extend(palette.into_iter().map(|m| m.rows));
        if let Some(posed) = posed_box(&part.boxes, slot) {
            *bounds = posed;
        }
        match union.as_mut() {
            Some((lo, hi)) => grow(lo, hi, bounds.0, bounds.1),
            None => union = Some(*bounds),
        }
    }
    if let Some(union) = union {
        instance.union = union;
    }
    instance.posed = true;
    true
}

// The pregame birds' instances.
mod birds;

#[cfg(test)]
pub(crate) mod tests;
