//! The 3D pass on the **window** path: the depth attachment, the framing, and
//! the subject that is drawn.
//!
//! [`crate::mesh`] is the pass itself, and `mesh_picture_tests` renders it headless
//! through [`OffscreenTarget::with_depth`](crate::OffscreenTarget::with_depth).
//! This module is the other half — what a swapchain needs that an offscreen
//! image does not, which is exactly two things:
//!
//! 1. **A depth image that is reallocated when the window resizes.** An
//!    offscreen target allocates its depth once because its extent never
//!    changes. A swapchain's does, every time the user drags an edge, and a
//!    depth image left at the old extent is either a framebuffer validation
//!    error or a picture rendered into the wrong rectangle.
//! 2. **A camera derived per frame**, because the aspect ratio is the window's
//!    and moves with it.
//!
//! # The framing is the composition root's, not this crate's
//!
//! [`SceneCamera`] carries `up`, the eye axis and the field of view, and every
//! one of them arrives from `eden-cli`. The composition root
//! writes `up = (0, 0, −1)` as *data about the game's world*, and this crate turns
//! that into clip space. Nothing here names an axis of its own.
//!
//! **The camera can be DERIVED or CHOSEN, and both are the caller's call.**
//! [`Scene::frame_on`] selects whose bounding box a derived camera is fitted
//! to; [`Scene::set_pose`] replaces the derivation with an explicit
//! `eye`/`target` in game world space. Under a pose this crate still owns
//! `near`, `far` and `aspect`: *what crosses is a pose as scalars, never a matrix and never an
//! input event.*
//!
//! # A part arrives PLACED, and the transform is never defaulted
//!
//! [`Scene::load`] takes a [`Transform`] by position, and there is no
//! `Default` on it. That is deliberate and it is a stronger rule than the
//! light rig's: a defaulted rig draws the wrong *lighting*, which a viewer can
//! see is wrong, whereas a forgotten transform draws **every instance of a
//! model stacked at the origin** — which reads as *"the parts did not load"*,
//! a missing parameter wearing the costume of a decode failure.
//!
//! It is also what makes instancing possible at all: one [`Scene::load`] per
//! instance shares no vertex block with its neighbours in the archive, but a
//! caller that uploads a model once and draws it many times pays 48 bytes per
//! instance instead of a copy. Measured on map `291861`: 3,776 instances of
//! 336 models baked to **129.2 MB**; the same map is **337 uploads**.
//!
//! # The atlas identity arrives with the part, and is never derived here
//!
//! A part is drawn textured when [`Scene::load`] is handed an [`AtlasId`] for
//! it. That handle comes from [`Scene::upload_atlas`], and **which** atlas a
//! part wants is decided outside this crate: the mapping is authored per
//! material layer in the model file (`eden_assets::composite::blit_slot_for`).
//! So the composition root uploads a subject's atlases, joins each part's slot to the handle it got back, and
//! passes the handle in. Nothing here interprets a slot.
//!
//! The atlas decision is not this module's; the field it is delivered
//! through is, because a [`MeshDraw`](crate::mesh::MeshDraw) is built here and
//! nowhere else.
//!
//! # The lighting arrives with the pass, and is never derived here
//!
//! [`Scene::new`] takes a [`LightRig`] because [`MeshPass::with_rig`] writes it
//! into a uniform buffer at construction. So the scene's own lights have to be
//! known before the pass is built — and they are: the composition root decodes
//! the chapter before it opens a window. It is a required parameter, not a
//! default (the pregame character doll's two directionals over the
//! renderer's diagnostic grey and no omni lights), so the scene-lit join
//! cannot be forgotten.
//!
//! **It can also be replaced afterwards, and that is not a retreat from the
//! sentence above.** One window draws more than one chapter, each with its own
//! ambient and its own omni lights, so the rig has to be able to *change* — but
//! rebuilding the pass to carry a new one would mint a new pass tag and
//! silently untexture every part already loaded. [`Scene::set_rig`] rewrites
//! the uniform buffer the existing descriptors already point at instead, and
//! [`Scene::new`]'s parameter stays required: a defaulted value is invisible at
//! a call site and an explicitly called setter is not.
//!
//! # A scene holds SEVERAL subjects, and the difference is framing
//!
//! [`Scene::load`] is the one upload entry for *geometry* — the placeholder is
//! a *caller* of it and not a special case inside it — and its first argument
//! names which [`Subject`] the part belongs to. There are three: the
//! character, the chapter's environment, and its props. The environment is
//! thousands of units across and the character is about a hundred and fifty,
//! so **a single union bounding box frames one of them and loses the other**;
//! and a map's props reach outside its ground by enough to cost the ground
//! **14.8 %** of its framed width, which is why they are a third subject
//! rather than part of the second. That is the whole reason the subject is
//! tracked:
//! [`Scene::frame_on`] chooses whose box the camera is derived from, and
//! everything loaded draws either way.
//!
//! **Subjects do not reorder anything.** The parts are held in one list in the
//! exact order they were loaded, and drawn in that order. The client draws in
//! its list's order, with no sort and no sky-first rule, so the caller's order
//! *is* the algorithm and this module must not have an opinion about it. The
//! subject is a label on a part, not a bucket it is moved into.
//!
//! Load order does not decide a part's hue: its base colour is
//! [`PartAppearance::base_colour`], supplied by the caller.

use vulkano::render_pass::Subpass;

use crate::{
    device::RenderDevice,
    error::RenderError,
    light::LightRig,
    mesh::{AtlasId, DepthRule, DrawBand, GpuMesh, MeshPass, PaletteMatrix, Transform},
};

mod atlas;
mod casters;
mod cells;
mod depth;
mod dx9s;
mod framing;
mod glow;
mod grass_order;
pub mod particles;
mod parts;
mod placeholder;
mod poses;
mod record;
pub mod stand_in;
pub mod sway;
pub mod types;
mod vis;
mod waiting;

use casters::CasterLists;
pub use depth::DepthAttachment;
pub use dx9s::Dx9sCasterCensus;
use framing::merge;
pub use record::{InstancedCensus, PartDrop, PartVerdict, outside_frustum};
use sway::{SwayPhase, SwayWind};
use types::{
    LaterPass, PartAppearance, PartGeometry, PartId, ReflectClass, Reflected, SceneCamera,
    ScenePose, SiblingBound, Subject,
};
pub use vis::{VisCells, VisPlane, VisPlanes};

/// [`Scene::scene_copy_atlas`]'s extent, texels: the scene colour is blitted
/// into it scaled (a refraction program reads it by screen-space coordinate,
/// so the aspect does not matter); wide enough that a 1080p frame loses
/// little to the scale.
pub const SCENE_COPY_EXTENT: [u32; 2] = [2048, 1024];

/// An axis-aligned bounding box in game world space: `(min, max)`.
///
/// A private alias so the per-subject list below is not a type
/// `clippy::type_complexity` refuses. It changes nothing for a caller: the
/// public accessors spell the tuple out.
type Bounds = ([f32; 3], [f32; 3]);

/// Mints [`PartId`]s, process-wide and never reused.
///
/// Global rather than per [`Scene`] deliberately: two scenes in one process
/// would otherwise both start at 0, and a handle from one would resolve
/// cleanly in the other. A single counter makes cross-scene confusion
/// unrepresentable instead of merely unlikely.
static NEXT_PART_SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// One uploaded part: the subject it belongs to, where it sits, and how it
/// looks.
/// A part's passes prepared per (pass, colour bits,
/// textures, cubes); an entry whose pipeline is no longer the pass's (a new
/// subpass) is prepared again.
type Dx9sTinted = std::collections::HashMap<
    (
        usize,
        [u32; 4],
        Vec<Option<crate::mesh::AtlasId>>,
        Vec<Option<crate::dx9s::cube::CubeId>>,
    ),
    crate::dx9s::draw::Dx9sPrepared,
>;

/// A part's geoset LODs ([`Scene::set_lod_windows`]).
#[derive(Debug, Clone)]
struct PartLod {
    /// The whole uploaded index block and where it starts in its page.
    block: (vulkano::buffer::Subbuffer<[u16]>, u32),
    /// Each LOD's `(first index, index count)` in the block.
    windows: [(u32, u32); 3],
    /// The LOD drawn, `0..=2`.
    current: u8,
    /// [`Scene::set_lod_anchor`]: the model's origin and `(radius, height)`.
    anchor: Option<([f32; 3], (f32, f32))>,
}

#[derive(Debug, Clone)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent per-part draw flags"
)]
struct SubjectPart {
    subject: Subject,
    /// This part's handle, for [`Scene::set_palette`].
    id: PartId,
    /// The transform palette: **one matrix per vertex group, in group order**,
    /// or `None` to place the whole part with [`SubjectPart::transform`].
    ///
    /// Owned rather than borrowed, because a [`Scene`] outlives the call that
    /// posed it and a borrow would tie frame lifetime to the caller's buffer —
    /// the same reason `MeshDesc` is lifetime-free and `Geoset` is not.
    ///
    /// **Not in [`PartAppearance`]**, which is per part and per *load*. See
    /// [`PartId`].
    palette: Option<Vec<PaletteMatrix>>,
    /// `bounds` follows the palette ([`Scene::set_posed`]), so the part is
    /// culled like an unposed one. `false`: a posed part is never culled.
    posed_bounds: bool,
    /// [`Scene::set_keep_radius`]: past this 2-D distance from the eye the
    /// part is not drawn.
    keep_radius: Option<f32>,
    /// [`Scene::set_hidden`]: neither drawn nor cast.
    hidden: bool,
    /// [`Scene::set_part_lamps`]: the map's lamps do not
    /// light it (its per-draw lamp word is empty).
    lamps_off: bool,
    /// [`Scene::set_keep_fade`]: the last this many units inside the keep
    /// radius fade the part's alpha to 0.
    keep_fade: Option<f32>,
    /// [`Scene::set_prop_fade`]: the last this many units inside the keep
    /// radius, from its origin, fade it as a model (`opacity`'s route).
    prop_fade: Option<f32>,
    /// [`Scene::set_fade_in`]: its alpha is scaled by
    /// [`Scene::set_fade_in_opacity`]'s value (a late-loaded group appearing).
    fade_in: bool,
    /// [`Scene::set_opacity`]: the model's own fade.
    opacity: f32,
    /// [`Scene::add_instance`]: more placements of this part, each with its
    /// own transform and box (the part's own is the first). Drawn, never cast.
    instances: Vec<PartInstance>,
    /// Its placements by ground cell (`scene::cells`), built on first use
    /// and dropped when a placement changes.
    cells: std::sync::OnceLock<cells::PlaceCells>,
    mesh: GpuMesh,
    /// [`Scene::set_lod_windows`]: the geoset's three LOD index ranges in its
    /// whole uploaded index block, and which one draws; `None` = one range.
    lod: Option<Box<PartLod>>,
    /// The part's model→world transform, carried verbatim from
    /// [`Scene::load`] into `MeshDraw::transform`.
    ///
    /// **The caller's, and nothing here may supply one.** See [`Transform`]:
    /// a defaulted identity stacks every instance of a model at the origin,
    /// which reads as a decode failure rather than as a missing parameter.
    transform: Transform,
    /// How the part looks. **The caller's, decided before the part ever
    /// reached this module** — see [`PartAppearance`].
    appearance: PartAppearance,
    /// The part's world-space box, [`PartGeometry::min`]/`max` as loaded:
    /// what [`Scene::record`] culls against and measures view distance to.
    bounds: ([f32; 3], [f32; 3]),
    /// The material's depth rule and queue band, [`Scene::set_draw_state`];
    /// [`DepthRule::OPAQUE`] and [`DrawBand::OPAQUE`] until one is set.
    depth: DepthRule,
    band: DrawBand,
    /// The stage program, [`Scene::set_stages`]; `None` = the legacy draw.
    stages: Option<crate::StageMaterial>,
    /// Passes `1..`, [`Scene::set_later_passes`]; empty until set.
    later: Vec<LaterPass>,
    /// Passes drawn behind the part's translated `DX9S`
    /// passes ([`Scene::set_translated_later_passes`]); empty until set.
    translated_later: Vec<LaterPass>,
    /// The face-cull mode, [`Scene::set_cull`]; two-sided until one is set.
    cull: crate::FaceCull,
    /// Whether it casts into the sun shadow map, [`Scene::set_casts_shadow`].
    casts_shadow: bool,
    /// Whether Day and Night's finish leaves it its colour,
    /// [`Scene::set_keeps_colour`].
    keeps_colour: bool,
    /// Its own bound among its siblings, [`Scene::set_sibling_bound`].
    sibling: Option<SiblingBound>,
    /// Its own bound among all of its band, [`Scene::set_sort_bound`].
    sort_bound: Option<SiblingBound>,
    /// Its translated `DX9S` passes, [`Scene::set_dx9s`]; empty = the stage
    /// path.
    dx9s: Vec<crate::dx9s::draw::Dx9sPrepared>,
    /// Its translated passes waiting for their pipelines on a worker
    /// (`Scene::poll_dx9s`): the part is not drawn meanwhile, unless it
    /// already draws translated passes (`SubjectPart::dx9s_waits`).
    dx9s_pending: Vec<crate::dx9s::draw::Dx9sMaterial>,
    /// The stage pipelines it is drawn with that are not built yet
    /// ([`Scene::queue_pipelines`]): the part is hidden while there are any.
    stage_waits: Vec<crate::mesh::registry::SlotKey>,
    /// The materials `dx9s` was prepared from, kept to
    /// prepare them again when the subpass changes (each prepared pass holds
    /// a pipeline built for the old one: [`Scene::set_subpass`]).
    dx9s_materials: Vec<crate::dx9s::draw::Dx9sMaterial>,
    /// Its passes prepared at each `grModelColor` an
    /// animated colour ramp has visited ([`Scene::set_dx9s_model_colour`]):
    /// a looping ramp re-prepared its pass (buffers + sets) on every change.
    dx9s_tinted: Dx9sTinted,
    /// A living agent's part, whose shadow is cut past
    /// its distance ([`Scene::set_agent_caster`]).
    agent_caster: bool,
    /// The model's `.dat` file id, for a shadow refusal
    /// ([`Scene::set_model_file`]); debug builds only.
    #[cfg(debug_assertions)]
    model_file: Option<u32>,
    /// Its class in the water reflection, [`Scene::set_reflect_class`].
    reflect: ReflectClass,
    /// What its half alpha is, [`Scene::set_soft_alpha`].
    soft: types::SoftAlpha,
    /// Its horizon-cull cells, [`Scene::set_vis_cells`]; `None` = not culled.
    vis_cells: Option<VisCells>,
    /// What it casts while its translated passes draw it
    /// ([`dx9s::Dx9sCaster`], set with them).
    dx9s_caster: Option<dx9s::Dx9sCaster>,
}

/// One more placement of an instanced part ([`Scene::add_instance`]).
#[derive(Debug, Clone, Copy)]
struct PartInstance {
    transform: Transform,
    bounds: ([f32; 3], [f32; 3]),
}

/// The 3D half of a window frame: the pass, its depth image, and the subjects.
///
/// Held by [`WindowUi`](crate::WindowUi) and reached only through it, because
/// the depth attachment and the render pass have to agree about the format and
/// only that type owns both.
#[derive(Debug)]
#[allow(
    clippy::struct_field_names,
    reason = "`scene_copy` is the scene-copy atlas, named after `Scene::scene_copy_atlas`"
)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent render switches, each its own option"
)]
pub struct Scene {
    pass: MeshPass,
    /// [`Scene::scene_copy_atlas`], once made.
    scene_copy: Option<AtlasId>,
    depth: DepthAttachment,
    framing: SceneCamera,
    /// The uploaded parts, **in load order**, drawn in that order. Empty until
    /// something is loaded, which draws nothing rather than failing.
    ///
    /// The colour is [`PartAppearance::base_colour`]; load order decides
    /// nothing.
    parts: Vec<SubjectPart>,
    /// The indices in `parts` of the parts that cast into the sun shadow map
    /// ([`Scene::shadow_casters`]' rule), built on the first frame that asks
    /// and kept across frames; taken (rebuilt next time) by every change to
    /// the part list or a part's cast flag (`load`, `load_instance`,
    /// `clear_subject`, `set_casts_shadow`). A part's pose, box and texture are
    /// read each frame, so `set_posed` keeps it. The
    /// translucent casters' indices ride the same lists, so every change that
    /// rebuilds one rebuilds both.
    casters: std::sync::OnceLock<CasterLists>,
    /// The posed parts' palettes on the device.
    poses: poses::Poses,
    /// The instanced parts' sorted visible placements for the last record's
    /// camera (`record::SortedGroups`); `None` after any placement change.
    sorted: Option<record::SortedGroups>,
    /// Every atlas the parts name, culled or not (the bindless texture
    /// array's members), built on the first bindless record and kept across
    /// frames; `None` after a change to the part list or a part's textures
    /// (`load`, `load_instance`, `set_stages`, `set_later_passes`,
    /// `clear_subject`): ~0.8 ms per frame at Gadd's built every frame.
    live_atlases: Option<std::collections::HashSet<AtlasId>>,
    /// [`Scene::placement_serial`]: moved on wherever `sorted` is dropped and
    /// when a part turns posed or rigid.
    placement_serial: u64,
    /// [`Scene::prepass_serial`]: the rigid parts that went under opacity 1
    /// or came back to it ([`Scene::set_opacity`]).
    fade_serial: u32,
    /// [`Scene::select_lods`] left an anchored part at a reduced LOD.
    anchored_reduced: bool,
    /// The sway clock's start: the first frame recorded with a swaying part.
    sway_clock: Option<std::time::Instant>,
    /// The sway's wind ([`Scene::set_sway_wind`]).
    sway_wind: Option<SwayWind>,
    /// The sway phase across frames.
    sway_phase: SwayPhase,
    /// The sway and `grTime` held at these seconds
    /// ([`Scene::hold_clock`], a shot's `EDEN_ANIM_T`).
    held_clock: Option<f32>,
    /// [`Scene::freeze_clocks`]: the instant the scene's own clocks stopped.
    frozen_since: Option<std::time::Instant>,
    /// Parts the last [`Scene::record`] left out as wholly off screen.
    culled: usize,
    /// How many parts the last record found visible and
    /// translated, and how many draws it queued: the next record's list
    /// capacities (those lists grew from
    /// empty through ~360k foliage parts every frame).
    last_shown: (usize, usize, usize),
    /// The last record's CPU time building its draw list (cull, instance
    /// walk and sort, splices) before the mesh pass records.
    list_cpu: std::time::Duration,
    /// The last record's camera, `(view_proj, eye)`
    /// ([`Scene::part_verdict`]).
    last_view: Option<([f32; 16], [f32; 3])>,
    /// The water reflection's own per-record buffers
    /// ([`Scene::record_reflection`]), made at its first record.
    reflect_spare: Option<crate::mesh::ReflectSpare>,
    /// One spare per cube face ([`Scene::record_probe_face`]),
    /// as up to six faces record in one command buffer; made at a face's first
    /// record, dropped while the probe is off.
    probe_spares: [Option<crate::mesh::ReflectSpare>; crate::env_probe::FACE_COUNT],
    /// The glow's ([`Scene::record_glow`]), made when a stage part first
    /// glows, dropped while its row is off; then the light shafts', drawn
    /// apart in the same command buffer ([`Scene::record_shafts`]); then that
    /// of what keeps its colour ([`Scene::record_kept`]).
    glow_spares: [Option<crate::mesh::ReflectSpare>; 3],
    /// [`Scene::set_screen_light`].
    screen_light: bool,
    /// The classes the water reflection draws ([`Scene::set_reflected`]).
    reflected: Reflected,
    /// The water reflection draws every subject, not the props alone
    /// (the pregame backdrop: its environment and its character). Off by
    /// default, so the world's is unchanged.
    reflect_every_subject: bool,
    /// The horizon cull's planes ([`Scene::set_vis_planes`]); `None` draws
    /// every part.
    vis: Option<VisPlanes>,
    /// Whether the water reflection is drawn this frame
    /// ([`Scene::set_any_reflected`]).
    reflection: vis::ReflectionPass,
    /// Frustum culling on (always).
    cull: bool,
    /// One entry per subject that has anything loaded, in first-load order:
    /// the subject and the union of its parts' bounding boxes in game world
    /// space.
    ///
    /// A `Vec` and not a map because there are two of them and the order is
    /// the load order, which a map would throw away.
    bounds: Vec<(Subject, Bounds)>,
    /// Whose box the camera is derived from, or `None` for the union of every
    /// subject. See [`Scene::frame_on`].
    frame_on: Option<Subject>,
    /// The composition root's chosen pose, or `None` to derive one from
    /// [`Scene::frame_on`]'s box. See [`Scene::set_pose`].
    pose: Option<ScenePose>,
    /// The translated `DX9S` draw (`scene::dx9s`).
    dx9s: Option<crate::dx9s::draw::Dx9sPass>,
    /// Parts with translated passes draw them (the default);
    /// [`Scene::set_dx9s_enabled`] for the stage path.
    dx9s_on: bool,
    /// The map's lamps ([`Scene::set_map_lights`]): each draw takes up to 7
    /// over its box.
    map_lights: Vec<crate::light::OmniLight>,
    /// The particle sprites (`scene::particles`).
    particles: particles::ParticlePass,
    /// [`Scene::set_fade_in_opacity`]: the opacity of every
    /// [`Scene::set_fade_in`] part.
    fade_in_opacity: f32,
    /// Parts with translated passes waiting on a worker (`Scene::poll_dx9s`).
    dx9s_waiting: usize,
    /// The builds that had ended at the last look for them
    /// (`Dx9sPass::landed`); `None`: look again.
    dx9s_landed: Option<usize>,
    /// Parts waiting for stage pipelines (`Scene::poll_stage`), and the builds
    /// that had ended at the last look (`None`: look again).
    stage_waiting: usize,
    stage_ended: Option<u64>,
    /// [`Scene::parts_came_in`].
    came_in: usize,
    /// Each plain translated module's surface twin
    /// (`Translated::with_surface`), by the plain module's words; `None`
    /// where the twin does not translate.
    dx9s_twins: std::sync::Mutex<
        std::collections::HashMap<crate::dx9s::ModuleWords, Option<crate::dx9s::Translated>>,
    >,
    /// The parts still drawn by plain translated passes while the weather's
    /// surfaces are on (`Scene::weather_dx9s` takes a few a record), and
    /// whether the surfaces were on at the last record.
    dx9s_dry: Vec<PartId>,
    dx9s_surfaces: bool,
    /// That move is under way (parts queued, or its last
    /// builds in flight): `Scene::dx9s_weather_moving`.
    dx9s_moving: bool,
    /// [`Scene::set_post_grey`]: the post-off bloom quad's grey, and its
    /// pass for the current subpass (built at the first record after a
    /// switch).
    post: (Option<u8>, Option<crate::post::PostPass>),
}

impl Scene {
    /// Builds the mesh pass against `subpass`, which **must carry a depth
    /// attachment**, and takes ownership of the depth image behind it.
    ///
    /// `depth` is passed in rather than made here because the render pass
    /// `subpass` came from had to *declare* its format, so the attachment
    /// exists before the subpass does. Threading the same
    /// [`DepthAttachment`] through both is what makes "the render pass's
    /// declared format and the bound image's format agree" hold by
    /// construction instead of by two calls to
    /// [`RenderDevice::depth_format`](crate::RenderDevice::depth_format)
    /// happening to return the same answer.
    ///
    /// # `rig` is a parameter, and that is the fix rather than an ergonomic
    ///
    /// The rig is written into a uniform buffer **once, at construction**
    /// ([`MeshPass::with_rig`]), so the lighting has to be known before the
    /// pass exists — and it is: the composition root decodes the chapter's
    /// scene before it opens a window. It is required rather than defaulted
    /// to [`rig_uniform`](crate::light::rig_uniform) (the character doll's two
    /// directionals over [`DIAGNOSTIC_AMBIENT`](crate::light::DIAGNOSTIC_AMBIENT)
    /// and **no omni lights at all**): a defaulted parameter cannot be
    /// forgotten *visibly*. Build it with
    /// [`rig_uniform_from_scene_with_omni`](crate::light::rig_uniform_from_scene_with_omni).
    ///
    /// Nothing here reads a light. A rig is `Copy` plain data with no lifetime
    /// and no asset type in it, exactly as the atlas slot ordinal is, so this
    /// adds nothing to the seam set.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for any shader, layout, allocation or
    /// descriptor failure.
    pub fn new(
        device: &RenderDevice,
        subpass: &Subpass,
        depth: DepthAttachment,
        framing: SceneCamera,
        rig: LightRig,
    ) -> Result<Self, RenderError> {
        // The scene's passes allocate from an allocator of
        // their own, which goes with the scene (`with_own_descriptor_sets`).
        let device = &device.with_own_descriptor_sets();
        let pass = MeshPass::with_rig(device, subpass, rig)?;
        let dx9s = crate::dx9s::draw::Dx9sPass::new(device, subpass, rig)?;
        let particles = particles::ParticlePass::new(device, subpass)?;
        Ok(Self {
            pass,
            depth,
            framing,
            parts: Vec::new(),
            casters: std::sync::OnceLock::new(),
            poses: poses::Poses::default(),
            sorted: None,
            live_atlases: None,
            placement_serial: 0,
            fade_serial: 0,
            anchored_reduced: false,
            sway_clock: None,
            sway_wind: None,
            sway_phase: SwayPhase::default(),
            held_clock: None,
            frozen_since: None,
            culled: 0,
            last_shown: (0, 0, 0),
            list_cpu: std::time::Duration::ZERO,
            last_view: None,
            reflect_spare: None,
            probe_spares: std::array::from_fn(|_| None),
            glow_spares: [None, None, None],
            screen_light: false,
            reflected: Reflected::ALL,
            reflect_every_subject: false,
            vis: None,
            reflection: vis::ReflectionPass::Record,
            cull: true,
            bounds: Vec::new(),
            frame_on: None,
            pose: None,
            dx9s: Some(dx9s),
            dx9s_on: true,
            map_lights: Vec::new(),
            particles,
            fade_in_opacity: 1.0,
            dx9s_waiting: 0,
            dx9s_landed: None,
            stage_waiting: 0,
            stage_ended: None,
            came_in: 0,
            dx9s_twins: std::sync::Mutex::default(),
            dx9s_dry: Vec::new(),
            dx9s_surfaces: false,
            dx9s_moving: false,
            scene_copy: None,
            post: (None, None),
        })
    }

    /// Draws into `subpass` (another sample count, `crate::antialias`) from
    /// here on: the mesh, DX9S and particle pipelines are asked again, and
    /// every translated part is prepared again (else its
    /// prepared passes held pipelines of the old render pass, and every
    /// record failed `VUID-vkCmdDrawIndexed-renderPass-02684` after an MSAA
    /// change: a frozen view).
    /// The subpass this scene's pipelines are built for (a UI
    /// viewport's water follows it, `ui_viewport::scene_water`).
    pub(crate) const fn subpass(&self) -> &Subpass {
        self.pass.subpass()
    }

    pub(crate) fn set_subpass(&mut self, subpass: &Subpass) {
        self.pass.set_subpass(subpass);
        if let Some(dx9s) = self.dx9s.as_mut() {
            dx9s.set_subpass(subpass);
        }
        self.particles.set_subpass(subpass);
        self.reprepare_dx9s();
        self.forget_stage_waits();
        self.post.1 = None;
    }

    /// Draws the client's post-off bloom quad (`crate::post::PostPass`) at
    /// `grey` over this scene's viewport after everything else
    /// [`Scene::record`] draws, or no quad (`None`, the default). The pregame
    /// backdrop's: the chapter's bloom covers the backdrop and the character
    /// together.
    /// A map's goes through its
    /// compositor instead.
    pub fn set_post_grey(&mut self, grey: Option<u8>) {
        self.post.0 = grey;
    }

    /// Marks `part` as fading in with [`Scene::set_fade_in_opacity`] (a
    /// group loaded after the map shows: the foliage).
    /// Scales the alpha a blended draw emits, as the keep fade does. Returns
    /// whether `part` named a live part.
    pub fn set_fade_in(&mut self, part: PartId, on: bool) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        held.fade_in = on;
        self.placements_changed();
        true
    }

    /// Fades one part to `opacity` (`0..=1`; 1 = as loaded): the client's
    /// model fade. Below 1 an unblended part draws `SRCALPHA/INVSRCALPHA` in
    /// band 11 at that alpha (its op-0 alpha is
    /// DIFFUSE, so `opacity` alone); a blended or cut-out part keeps its
    /// equation and test with its alpha scaled. At 0 it is not drawn (it still
    /// casts). Below 1 it is outside the camera prepass: what is seen through
    /// it is not hidden. Returns whether `part` named a live part.
    pub fn set_opacity(&mut self, part: PartId, opacity: f32) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        let faded = held.faded();
        held.opacity = opacity.clamp(0.0, 1.0);
        if held.faded() != faded {
            let rigid = !casters::posed_now(held);
            if rigid {
                self.fade_serial = self.fade_serial.wrapping_add(1);
            }
            if let Some(lists) = self.casters.get_mut() {
                lists.unmark();
            }
        }
        true
    }

    /// Drops the kept sorted placements and moves
    /// [`Scene::placement_serial`] on: a placement, the cast set, a keep rule
    /// or a part's posed state changed.
    fn placements_changed(&mut self) {
        self.sorted = None;
        self.placement_serial = self.placement_serial.wrapping_add(1);
    }

    /// A count that moves on with every change to what casts and from where
    /// (parts loaded or dropped, placements added, the cast and hidden flags,
    /// keep radii, a part turning posed or rigid). The shadow pass keeps its
    /// rigid caster lists while it and the light boxes are unchanged.
    #[must_use]
    pub const fn placement_serial(&self) -> u64 {
        self.placement_serial
    }

    /// [`Scene::placement_serial`] for the camera prepass, which leaves the
    /// faded parts out: it moves on too when a rigid part's
    /// [`Scene::set_opacity`] crosses 1.
    #[must_use]
    pub(crate) const fn prepass_serial(&self) -> u64 {
        /// Above any count of placement changes in a run.
        const FADES: u32 = 32;
        self.placement_serial ^ ((self.fade_serial as u64) << FADES)
    }

    /// The opacity of every [`Scene::set_fade_in`] part, `0..=1`.
    pub const fn set_fade_in_opacity(&mut self, opacity: f32) {
        self.fade_in_opacity = opacity;
    }

    /// Replaces the light rig **without rebuilding the pass**, so every
    /// [`AtlasId`] already handed out stays valid.
    ///
    /// # Why a scene needs this at all
    ///
    /// One window can draw more than one chapter. Each chapter carries its own
    /// ambient and its own models' omni lights, so a scene switch changes the
    /// rig — and the rig is written into a uniform buffer when
    /// [`MeshPass::with_rig`] builds the pass. Rebuilding the pass to carry a
    /// new one would mint a new pass tag and **silently untexture everything
    /// already loaded**: 22 environment textures and 2 composite atlases would
    /// resolve to nothing and their parts would draw flat, which is the defect
    /// class an atlas handle's generation exists to prevent,
    /// arriving from the other direction. [`MeshPass::set_rig`] rewrites the
    /// buffer every descriptor already points at instead.
    ///
    /// # This is an UPDATE PATH and NOT a default — read the two together
    ///
    /// [`Scene::new`]'s `rig` is **still required and must stay so**. The
    /// defect that made it required is a rig nobody supplied — see that
    /// constructor's docs, which are not superseded by this method and are not
    /// weakened by it. **A defaulted parameter is invisible at a call site; an
    /// explicitly called setter is not**, and that difference is the whole of
    /// why one is refused and the other is offered. A caller that never calls
    /// this keeps exactly what it was obliged to pass.
    ///
    /// # Errors
    ///
    /// As [`MeshPass::set_rig`]: [`RenderError::Vulkan`] if the uniform buffer
    /// cannot be written. Unreachable between frames on the window path, where
    /// the present already waited on its fence.
    pub fn set_rig(&mut self, rig: LightRig) -> Result<(), RenderError> {
        if let Some(dx9s) = self.dx9s.as_mut() {
            dx9s.set_rig(rig)?;
        }
        self.pass.set_rig(rig)
    }

    /// The map's lamps (`LITE`, `crate::map_light::MapLighting::points`): each
    /// draw then takes the client's per-draw selection, up to
    /// [`crate::map_light::DRAW_OMNI_CAP`] over its box in map order
    /// (`select_draw_lights`).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the light table cannot be uploaded.
    pub fn set_map_lights(
        &mut self,
        lights: &[crate::light::OmniLight],
    ) -> Result<(), RenderError> {
        let gpu: Vec<crate::map_light::MapLightGpu> = lights.iter().map(Into::into).collect();
        self.pass.set_map_lights(&gpu)?;
        if let Some(dx9s) = self.dx9s.as_mut() {
            dx9s.set_map_lights(&gpu)?;
        }
        self.map_lights = lights.to_vec();
        Ok(())
    }

    /// Sets the map's haze, so props fog with the ground they stand on.
    ///
    /// As [`MeshPass::set_fog`], whose docs carry the operands, the
    /// `[0, 1, 0, 0]` fog-off constant, and the rule that this colour must be the SAME
    /// `MapSky::haze_color` the terrain and the sky shell are given.
    ///
    /// # Errors
    ///
    /// As [`MeshPass::set_fog`]: [`RenderError::Vulkan`] if the uniform buffer
    /// cannot be written.
    pub fn set_fog(
        &mut self,
        fog_params: [f32; 4],
        fog_colour: [f32; 4],
    ) -> Result<(), RenderError> {
        if let Some(dx9s) = self.dx9s.as_mut() {
            dx9s.set_fog(fog_params, fog_colour)?;
        }
        self.pass.set_fog(fog_params, fog_colour)
    }

    /// The next frames' air fog for the draws after its
    /// apply (`crate::fog::FogPass::air_terms`), the classic, particle and
    /// translated draws alike; `None` is off. `volume`: the froxel volume
    /// they read while the air has one.
    pub(crate) fn set_air_fog(
        &mut self,
        air: Option<[[f32; 4]; 6]>,
        volume: Option<crate::fog::volume::AirVolume>,
    ) -> Result<(), RenderError> {
        if let Some(dx9s) = self.dx9s.as_mut() {
            dx9s.set_air_fog(air, volume.clone())?;
        }
        self.pass.set_air_fog(air, volume)
    }

    /// The fog [`Scene::set_fog`] last set: `(params, colour RGBA)`.
    #[must_use]
    pub fn fog(&self) -> ([f32; 4], [f32; 4]) {
        self.pass.fog()
    }

    /// Places the next [`Scene::record`]'s viewport at `origin` (framebuffer
    /// pixels); `record`'s extent stays its size and aspect. For a UI viewport
    /// slot (`ui_viewport`), which resets it to `[0, 0]` after.
    pub(crate) fn set_viewport_origin(&mut self, origin: [f32; 2]) {
        self.pass.set_viewport_origin(origin);
        // The translated passes record their own viewport.
        if let Some(dx9s) = self.dx9s.as_mut() {
            dx9s.set_viewport_origin(origin);
        }
    }

    /// The depth attachment, for the render pass that has to name its format
    /// and the framebuffer that has to bind its view.
    pub fn depth(&mut self) -> &mut DepthAttachment {
        &mut self.depth
    }

    /// Adds one part to `subject`: a descriptor, the geoset's vertex block,
    /// and one LOD's indices.
    ///
    /// **The one upload entry.** Every caller comes through here, including
    /// [`Scene::load_placeholder`], so there is one place that knows how a part
    /// becomes a draw.
    ///
    /// The part joins the end of the draw list. **Order is the caller's** and
    /// nothing here reorders it — see the module docs.
    ///
    /// `geometry` carries the descriptor, the two byte blocks and the part's
    /// bounding box **in game world space, with `transform` already applied**.
    /// The box is **the caller's**, not derived here, for two reasons that
    /// both matter:
    ///
    /// 1. Reading positions back out of the vertex block would make the
    ///    renderer perform the same layout arithmetic `eden-assets` already
    ///    performed, so a wrong layout would move the box and the picture
    ///    together (`mesh.rs`, *"the bytes are bound raw"*).
    /// 2. **The exact world box of a rotated part is not a function of its
    ///    local box.** Rotating a box and taking the extent of the result
    ///    inflates it, and an inflated box is a wrong camera — the reason
    ///    `eden-client`'s `bake_instance` computes its box from the vertices it
    ///    wrote rather than from a rotated source box. A caller that has only
    ///    the local box may pass the inflated one; it must know that it did.
    ///
    /// `transform` is the part's model→world matrix, **required and never
    /// defaulted**. See [`Transform`]: [`Transform::IDENTITY`] is correct for a
    /// subject whose vertices are already in world space — the character, the
    /// backdrop, a terrain patch — and has to be written, because a *forgotten*
    /// transform draws every instance of a model stacked at the origin, which
    /// reads as *"the parts did not load"*.
    ///
    /// `appearance` is **the caller's throughout, and this module must not
    /// derive any of it** — see [`PartAppearance`]. All four fields are
    /// authored in the model file or its material and are unknowable from
    /// anything [`Scene`] can see.
    ///
    /// # Errors
    ///
    /// As [`MeshPass::upload_mesh`].
    pub fn load(
        &mut self,
        subject: Subject,
        geometry: PartGeometry<'_>,
        transform: Transform,
        appearance: PartAppearance,
    ) -> Result<PartId, RenderError> {
        let PartGeometry {
            desc,
            vertices,
            indices,
            min,
            max,
        } = geometry;
        let mesh = self.pass.upload_mesh(desc, vertices, indices)?;
        let id = PartId(NEXT_PART_SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        self.live_atlases = None;
        self.parts.push(SubjectPart {
            subject,
            id,
            // `None`, and a caller that wants the part skinned calls
            // `set_palette` next. NOT a parameter here: see `PartId`.
            palette: None,
            posed_bounds: false,
            keep_radius: None,
            hidden: false,
            lamps_off: false,
            keep_fade: None,
            prop_fade: None,
            fade_in: false,
            opacity: 1.0,
            instances: Vec::new(),
            cells: std::sync::OnceLock::new(),
            dx9s: Vec::new(),
            dx9s_pending: Vec::new(),
            stage_waits: Vec::new(),
            dx9s_materials: Vec::new(),
            dx9s_tinted: Dx9sTinted::default(),
            reflect: ReflectClass::Props,
            soft: types::SoftAlpha::Rim,
            agent_caster: false,
            #[cfg(debug_assertions)]
            model_file: None,
            vis_cells: None,
            dx9s_caster: None,
            mesh,
            lod: None,
            transform,
            appearance,
            bounds: (min, max),
            depth: DepthRule::OPAQUE,
            band: DrawBand::OPAQUE,
            stages: None,
            later: Vec::new(),
            translated_later: Vec::new(),
            cull: crate::FaceCull::None,
            casts_shadow: true,
            keeps_colour: false,
            sibling: None,
            sort_bound: None,
        });
        let _ = self.casters.take();
        self.placements_changed();

        match self.bounds.iter_mut().find(|(held, _)| *held == subject) {
            Some((_, held)) => merge(held, min, max),
            None => self.bounds.push((subject, (min, max))),
        }
        Ok(id)
    }

    /// Holds the scene's own clocks (the foliage sway, the
    /// translated programs' `grTime`) at `held` seconds; `None` runs them on
    /// the wall clock. A headless shot holds them at `EDEN_ANIM_T`, as it
    /// holds the props, the water and the sky, so two shots of one frame
    /// are equal.
    pub fn hold_clock(&mut self, held: Option<f32>) {
        self.held_clock = held;
        if let Some(dx9s) = self.dx9s.as_mut() {
            dx9s.hold_time(held);
        }
    }

    /// The viewer's "Freeze world": stops the sway and `grTime` where they
    /// are; off, they go on from there with no jump.
    pub fn freeze_clocks(&mut self, on: bool) {
        let now = std::time::Instant::now();
        let (frozen, pause) = match (on, self.frozen_since) {
            (false, None) => return,
            // Again each frame: the pass may have been made since.
            (true, Some(at)) => (Some(at), std::time::Duration::ZERO),
            (true, None) => (Some(now), std::time::Duration::ZERO),
            (false, Some(at)) => (None, now.duration_since(at)),
        };
        self.frozen_since = frozen;
        self.sway_clock = self.sway_clock.map(|c| c.checked_add(pause).unwrap_or(c));
        if let Some(dx9s) = self.dx9s.as_mut() {
            dx9s.freeze_time(frozen, pause);
        }
    }

    /// This frame's sway constants: `znAfs = (16, 0.2, 0, phase)`, or off when no part sways.
    /// The phase runs at [`SWAY_SPEED`](sway::SWAY_SPEED) from the first such frame (or the
    /// held clock's seconds).
    fn sway_constants(&mut self) -> [f32; 4] {
        if !self.parts.iter().any(|part| part.mesh.sways) {
            return [0.0; 4];
        }
        let seconds = if let Some(held) = self.held_clock {
            f64::from(held)
        } else {
            let now = self.frozen_since.unwrap_or_else(std::time::Instant::now);
            now.duration_since(*self.sway_clock.get_or_insert(now))
                .as_secs_f64()
        };
        self.sway_phase.constants(seconds, self.sway_wind)
    }

    /// The foliage sway's wind from the next record on
    /// (`None`: today's constant sway; the phase stays continuous across a
    /// change).
    pub const fn set_sway_wind(&mut self, wind: Option<SwayWind>) {
        self.sway_wind = wind;
    }

    /// How many loaded parts currently carry a palette.
    ///
    /// Reported for the reason `eden_client::CharacterGeometry::posed` gives:
    /// **a character drawn unskinned looks exactly like one drawn correctly**
    /// in a still frame, because a bind pose is the identity. A zero here
    /// beside a non-zero part count is the only cheap way to tell them apart
    /// without an animation clock.
    #[must_use]
    pub fn posed_parts(&self) -> usize {
        self.parts
            .iter()
            .filter(|part| part.palette.is_some())
            .count()
    }

    /// Drops every part loaded under `subject`, and its bounding box with
    /// them.
    ///
    /// **The other half of replacing a subject**, and deliberately not an
    /// upload: [`Scene::load`] stays the one place a part becomes a draw, so
    /// replacing is *clear then load through the same door* rather than a
    /// second entry with its own idea of what a part is.
    ///
    /// # Why this cannot reorder the picture
    ///
    /// [`Scene::record`] draws [`Scene::parts`](Scene) in order and the order
    /// is the algorithm. `retain` keeps the surviving parts in their existing
    /// relative order, and the parts loaded afterwards join the end — so
    /// clearing the character and reloading it leaves an environment loaded
    /// first still loaded first, with the same neighbours.
    ///
    /// The composition root **does** clear the environment while a character
    /// is loaded — that is what a chapter switch is — and the character
    /// consequently moves ahead of the new environment in the list. That is
    /// harmless because **this pass is opaque and depth-tested with blending
    /// off**, so the draw order decides no pixel, and a part's colour is
    /// [`PartAppearance::base_colour`], fixed at [`Scene::load`], so clearing a
    /// subject re-dyes nothing.
    ///
    /// Clearing a subject that has nothing loaded is a no-op rather than an
    /// error.
    ///
    /// **The subject's atlases and cubes go with it**: each one a removed part
    /// named (its translated passes' included) and no remaining part names is
    /// released (`MeshPass::release_atlases`, `Dx9sPass::release_cubes`),
    /// and its slot is reused by a later upload under a new generation, so a
    /// handle kept past this call names nothing rather than another texture.
    /// The scene colour copy ([`Scene::scene_copy_atlas`]) is the scene's
    /// own and is never released here. An atlas uploaded but named by no part
    /// (a load that failed before its parts arrived) is not released here:
    /// [`Scene::clear_map`] does.
    ///
    /// The parts' GPU buffers are released here only in the sense that this
    /// drops *this* type's handles: a command buffer already submitted holds
    /// its own, so a replacement between frames cannot pull a buffer out from
    /// under work in flight.
    pub fn clear_subject(&mut self, subject: Subject) {
        let (removed, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.parts)
            .into_iter()
            .partition(|part| part.subject == subject);
        self.parts = kept;
        self.recount_waiting();
        let (atlases, cubes) = dx9s::named_textures(&removed);
        self.release_unnamed(atlases, cubes);
        self.live_atlases = None;
        let _ = self.casters.take();
        self.placements_changed();
        self.bounds.retain(|(held, _)| *held != subject);
    }

    /// The map goes: [`Subject::Props`], [`Subject::Environment`] and
    /// [`Subject::Agents`] cleared,
    /// and every atlas and cube no remaining part names released, so the
    /// textures no part ever named go too (the particles', a mapper's white
    /// texel, a layer no material picked). **A caller's cache of this map's
    /// handles goes with it.**
    pub fn clear_map(&mut self) {
        self.clear_subject(Subject::Props);
        self.clear_subject(Subject::Environment);
        self.clear_subject(Subject::Agents);
        let cubes = self
            .dx9s
            .as_ref()
            .map_or_else(Vec::new, crate::dx9s::draw::Dx9sPass::held_cubes);
        self.release_unnamed(self.pass.held_atlases(), cubes);
    }

    /// Releases those of `atlases` and `cubes` that no part names (never the
    /// scene copy).
    fn release_unnamed(
        &mut self,
        atlases: impl IntoIterator<Item = AtlasId>,
        cubes: impl IntoIterator<Item = crate::dx9s::cube::CubeId>,
    ) {
        let (still_named, still_cubes) = dx9s::named_textures(&self.parts);
        self.pass.release_atlases(
            atlases
                .into_iter()
                .filter(|id| !still_named.contains(id) && Some(*id) != self.scene_copy),
        );
        if let Some(pass) = self.dx9s.as_mut() {
            pass.follow_atlases(&self.pass);
            pass.release_cubes(cubes.into_iter().filter(|id| !still_cubes.contains(id)));
        }
    }

    /// The device its passes allocate with (tests).
    #[cfg(test)]
    pub(crate) const fn pass_device(&self) -> &RenderDevice {
        self.pass.device()
    }

    /// Whether anything would be drawn.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::float_cmp,
    clippy::integer_division,
    reason = "counting texels of a 256x256 literal extent; an overflow or a \
              truncating divide here would be a bug in the TEST, which is the \
              same grant `mesh_picture_tests` takes and for the same reason. \
              `float_cmp` is exact ON PURPOSE: the far-plane assertions say \
              the framing camera's own number is returned UNCHANGED, and a \
              tolerance there would pass for a value that had been recomputed"
)]
// `pub(crate)`: `probe_target`'s GPU test loads the quad fixture.
pub(crate) mod tests;
