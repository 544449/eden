//! The scene's handle and description types: the camera and pose, the
//! subjects, the reflection classes, a part's geometry and appearance, its
//! later passes, sibling bound and id.

use eden_assets::model::MeshDesc;

use crate::mesh::{AlphaTest, AtlasId, Blend};

/// How the scene frames whatever subject it holds, in **game world space**.
///
/// Every field is an `[f32; 3]` or an `f32`, so a caller needs no maths crate
/// and no vulkano type to supply one — the same rule
/// [`crate::camera::camera`] is built around.
#[derive(Debug, Clone, Copy)]
pub struct SceneCamera {
    /// The game's world up. The composition root supplies `(0, 0, −1)` as
    /// *data about the game's world* rather than knowledge of a
    /// conversion, which is why it is a parameter and not a constant here.
    pub up: [f32; 3],
    /// The direction from the subject's centre toward the eye. **Must be
    /// perpendicular to `up`** — [`frame_bounding_box`](crate::camera::frame_bounding_box) refuses it otherwise,
    /// and the refusal is what keeps a top-down camera from quietly making a
    /// standing figure wider than tall.
    ///
    /// **Read only while the camera is derived.** A [`ScenePose`] supplies the
    /// eye directly, so this field is not consulted at all once one is set —
    /// which is the whole reason a pose is a separate type: a struct in which
    /// this field is silently ignored is a struct whose wrongness is invisible,
    /// and a wrongly-oriented render is *plausible* on
    /// symmetric geometry.
    pub axis: [f32; 3],
    /// Vertical field of view, in radians. Read on **both** the derived and
    /// the chosen-pose paths.
    pub fov_y_radians: f32,
}

/// A camera pose **chosen** by the composition root, in game world space, rather
/// than derived from a bounding box.
///
/// This is the camera boundary, and its shape is the rule: *what
/// crosses is a pose as scalars — never a matrix, and never an input event.*
/// [`Scene`](super::Scene) derives `near`, `far` and `aspect` from bounds and a swapchain
/// only it holds, so nothing about a depth range or a clip-space `y` direction
/// has to cross. A near plane appearing in this struct would mean the
/// conversion has leaked.
///
/// # Why this is a separate state and not extra fields on [`SceneCamera`]
///
/// `SceneCamera` must be able to express an explicit `eye`/`target`, and
/// `Scene` must accept one per frame. That is satisfied by
/// adding a type rather than by widening one: a single struct carrying `up`,
/// `axis`, `fov` **and** `eye`/`target` would have two of its five fields
/// ignored in whichever mode is live, and the ignored pair is `axis` — the one
/// whose wrongness is invisible in a picture (a mirrored render
/// is plausible on symmetric geometry). Two types make the mode a fact about
/// which one is set.
///
/// [`SceneCamera`] keeps its role unchanged: it is the **auto-framing**
/// parameter block, and `up` and `fov_y_radians` are read on both paths.
#[derive(Debug, Clone, Copy)]
pub struct ScenePose {
    /// Where the camera is, in game world space.
    pub eye: [f32; 3],
    /// What it looks at, in game world space.
    ///
    /// Must not equal `eye`, and the direction between them must not be
    /// parallel to [`SceneCamera::up`] — [`Scene::record`](super::Scene::record) returns
    /// [`RenderError::Framing`](crate::error::RenderError::Framing) rather than drawing a
    /// degenerate view.
    pub target: [f32; 3],
}

/// Which subject a loaded part belongs to.
///
/// A label, not a bucket: parts are drawn in load order regardless of it (see
/// the module docs). What it selects is **framing** — see
/// [`Scene::frame_on`](super::Scene::frame_on).
///
/// # A subject exists when framing on it differs from framing on its neighbour
///
/// That is the whole admission rule, and it is why placed scenery is not the ground.
/// [`Subject::Agents`] is the one exception, for its lifetime. Nothing here is a rendering mode, a pass or a bucket; adding a variant
/// that no camera would ever be pointed at separately adds a vocabulary with
/// no consumer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    /// The character, or the synthetic placeholder standing in for one.
    Character,
    /// The chapter's environment: its backdrop, its sky, its terrain, and
    /// anything else in the client's own draw list that defines the extent of
    /// the world.
    ///
    /// **Placed scenery is [`Subject::Props`] and not this**
    /// — see that variant for the measurement that separated them.
    Environment,
    /// Placed scenery: the models a map scatters across its ground, each drawn
    /// at its own transform.
    ///
    /// # Why this is not [`Subject::Environment`]
    ///
    /// Because framing on the two differs, which is this enum's admission rule.
    /// Some placed scenery reaches outside the map rect (boundary scenery, e.g.
    /// 49 of 3,084 prop parts on map `292251`), and framing the union of ground
    /// and props grows the framed radius, so the ground gets smaller in the
    /// picture. A camera framed on `Environment` gets the ground; one framed on
    /// `None` gets everything.
    ///
    /// **The rejected alternative was to load props as [`Subject::Character`]**
    /// — the enum already had two variants and props are not the ground. It is
    /// refused because it is a lie a later reader has to unpick: every
    /// `subject_len(Character)` log line, every `clear_subject(Character)` on a
    /// character switch, and every framing on the character doll would then be
    /// about the scenery as well.
    Props,
    /// The agents placed among the props ([`crate::agent::AgentLayer`]). Apart
    /// from them because they live longer: a quality change uploads the shown
    /// map's scenery again and keeps its agents' parts and textures.
    Agents,
}

/// A part's class in the water's planar reflection, as the client's reflection
/// options separate them: the props (the foliage with them) and the agents.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReflectClass {
    /// A placed prop (the default): drawn opaque and wholly unfaded.
    #[default]
    Props,
    /// A generated foliage plant (`Zones`): cut at its keep radius about the mirrored
    /// eye, never faded.
    Foliage,
    /// An agent's model (characters, gadgets, items).
    Agents,
}

/// What the half alpha of a depth-writing `SRCALPHA/INVSRCALPHA` part is
/// ([`crate::Scene::set_soft_alpha`]). Eden's own: the client blends every such
/// part in draw order, without alpha-to-coverage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SoftAlpha {
    /// The rim of one leaf among many that overlap (the scattered foliage):
    /// under MSAA its alpha is sample coverage, so the picture does not
    /// depend on which leaf draws first. The OIT pair takes the rim.
    Leaf,
    /// The rim of a cut-out (hair, a frayed sleeve): always blended. The OIT
    /// pair takes the rim.
    #[default]
    Rim,
    /// See-through as a whole (a ghost, a light beam): always one blended
    /// draw in the client's order, with the OIT pair as without it.
    Whole,
}

impl ReflectClass {
    /// Whether a part of this class at `opacity` (its model fade or keep
    /// fade from the mirrored eye) draws in the reflection: a plant whenever
    /// it is inside its keep radius, drawn whole (cut at the client's 2-D
    /// keep radius, never faded); a prop or an agent only unfaded (a fading
    /// one is blended).
    #[must_use]
    pub fn reflects_at(self, opacity: f32) -> bool {
        match self {
            Self::Foliage => opacity > 0.0,
            Self::Props | Self::Agents => opacity >= 1.0,
        }
    }
}

/// The classes the water reflection draws this frame
/// ([`Scene::set_reflected`](super::Scene::set_reflected)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "one switch per class")]
pub struct Reflected {
    /// [`ReflectClass::Props`].
    pub props: bool,
    /// [`ReflectClass::Foliage`].
    pub foliage: bool,
    /// [`ReflectClass::Agents`].
    pub agents: bool,
}

impl Reflected {
    /// Every class (the client's Reflections detail 3, "All").
    pub const ALL: Self = Self {
        props: true,
        foliage: true,
        agents: true,
    };

    /// Whether any class draws.
    #[must_use]
    pub const fn any(self) -> bool {
        self.props || self.foliage || self.agents
    }

    /// Whether `class` draws.
    #[must_use]
    pub const fn draws(self, class: ReflectClass) -> bool {
        match class {
            ReflectClass::Props => self.props,
            ReflectClass::Foliage => self.foliage,
            ReflectClass::Agents => self.agents,
        }
    }
}

/// One decoded part's geometry: the descriptor, its bytes, and the world-space
/// box it occupies.
///
/// **This is `eden-client`'s own part tuple, named.** `MapProps::part` already
/// returns `(desc, vertices, indices, min, max)` and the map view already
/// destructures exactly that, so this groups five parameters that arrive
/// together, are produced together, and have no meaning apart. It is what took
/// [`Scene::load`](super::Scene::load) back under `clippy::too_many_arguments` without an allow
/// when the transform and the base colour arrived.
///
/// It borrows, so it cannot be stored: the bytes are copied into device
/// buffers during [`Scene::load`](super::Scene::load) and nothing here outlives the call.
#[derive(Debug, Clone, Copy)]
pub struct PartGeometry<'a> {
    /// The geoset's vertex layout and counts. The seam
    /// type — plain `Copy` scalars, no lifetime, no vulkano.
    pub desc: MeshDesc,
    /// The vertex block, **bound raw**. Eden does not repack: a CPU repack
    /// would perform the same layout arithmetic `eden-assets` already
    /// performed, so a wrong layout would move the picture and the check
    /// together (`mesh.rs`, *"the bytes are bound raw"*).
    pub vertices: &'a [u8],
    /// One LOD's index block, `u16` little-endian.
    pub indices: &'a [u8],
    /// The part's bounding box in game world space, **with the transform already
    /// applied** — see [`Scene::load`](super::Scene::load) for why this module cannot derive it
    /// and why rotating a local box is not the same answer.
    pub min: [f32; 3],
    /// The other corner of [`PartGeometry::min`]'s box.
    pub max: [f32; 3],
}

/// Everything about how a part looks that **the caller decides and this module
/// must not derive**.
///
/// The four fields share one property and that is why they share a struct:
/// each is authored in the model file or its material, resolved in
/// `eden-client` or `eden-assets`, and **unknowable from anything
/// [`Scene`](super::Scene) can see**.
///
/// With a transform and a base colour, [`Scene::load`](super::Scene::load)'s
/// parameter list would reach eleven. This type and [`PartGeometry`] together
/// take it to five with no `clippy::too_many_arguments` allow, which is the
/// test of whether a grouping is real.
#[derive(Debug, Clone, Copy)]
pub struct PartAppearance {
    /// Straight RGB in `0.0..=1.0`, drawn when the part has no atlas or no
    /// texcoord. See `MeshDraw::base_colour`.
    ///
    /// # The caller's
    ///
    /// Cycling [`PART_COLOURS`](crate::light::PART_COLOURS) over the part list
    /// would make a part's hue a function of **load order**: with 64 terrain
    /// patches followed by 3,084 prop parts the ground draws as six repeating
    /// bands and a prop can share a hue with the ground directly beneath it.
    ///
    /// [`PART_COLOURS`](crate::light::PART_COLOURS) is public, so a caller
    /// that wants cycling writes `PART_COLOURS[i % PART_COLOURS.len()]` and
    /// owns the index.
    pub base_colour: [f32; 3],
    /// Which uploaded atlas this part samples, or `None` to draw flat.
    ///
    /// Decided per material layer: `mtl[0][layer] & 0x1F` selects one of the
    /// model's six blit-texture slots and `eden_assets::composite::
    /// blit_slot_for` is the whole of the mapping. See `MeshDraw::atlas`.
    pub atlas: Option<AtlasId>,
    /// The framebuffer blend equation, or `None` for the ordinary opaque case.
    ///
    /// `eden_assets::material::blend(ops[0])`; `None` is op 0 and only op 0.
    /// See `MeshDraw::blend`.
    pub blend: Option<Blend>,
    /// The alpha test lowered into `mesh.frag` as a `discard`, or `None`.
    ///
    /// `eden_assets::material::alpha_test(ops[0])`. See
    /// `MeshDraw::alpha_test`.
    pub alpha_test: Option<AlphaTest>,
}

/// One later pass (`p >= 1`) of a multi-pass material,
/// [`Scene::set_later_passes`](super::Scene::set_later_passes):
/// the same geometry drawn again right after pass 0, in the same queue
/// position, with its own stage program, blend row and alpha test.
/// Its depth test and write are pass 0's; only the comparison is its own.
#[derive(Debug, Clone, PartialEq)]
pub struct LaterPass {
    /// The pass's stage program and slot textures.
    pub stages: crate::StageMaterial,
    /// Its framebuffer equation (its final op's `BLEND_TABLE` row).
    pub blend: Option<Blend>,
    /// Its alpha test.
    pub alpha_test: Option<AlphaTest>,
    /// `ZFUNC`: `EQUAL` for a later pass, `LESSEQUAL` under material flag
    /// `0x40`.
    pub depth_func: crate::DepthFunc,
    /// The client biases its depth. Drawn without the bias; Day and Night's
    /// glow takes no such pass of a prop.
    pub biased: bool,
}

/// A part's own bound sphere, world space: centre and radius
/// ([`Scene::set_sibling_bound`](super::Scene::set_sibling_bound)).
///
/// The order key of an agent's parts **among themselves** in a band drawn
/// back to front, whatever program draws them. They
/// share the agent's box and so its painter distance, and a tie keeps the
/// part order -- which drew a flag's outer shell (row 9, depth-writing)
/// before the inner one it must composite over, rejecting it.
/// The client draws a band's submodels far to near, measured to the bound's
/// NEAREST point (view depth of the centre minus the radius), the quest markers
/// too.
pub type SiblingBound = ([f32; 3], f32);

/// A handle to one part [`Scene::load`](super::Scene::load) uploaded, so its **pose** can be
/// rewritten without re-uploading its **geometry**.
///
/// # Why a handle rather than a parameter on `load`
///
/// A transform palette is per part **and per pose**, and those are two
/// different rates. Geometry is uploaded once; a pose changes every frame an
/// animation is playing. Carrying the palette in [`PartAppearance`] or
/// [`PartGeometry`] would fix it at the *load* rate, so animating would mean
/// re-uploading a vertex buffer per frame — which is the same mistake, one
/// level up, that [`Transform`](crate::mesh::Transform) exists to prevent: 3,776 prop
/// instances baked to 129.2 MB before a per-draw transform replaced the bake.
///
/// # It is a SERIAL, never an index, and that is what makes it safe
///
/// [`Scene::clear_subject`](super::Scene::clear_subject) `retain`s, so every index after a
/// cleared part shifts. A handle that were an index would silently name **a different
/// part** after a chapter switch — a palette applied to the wrong geometry,
/// which draws placed, shaded and wrongly posed, the defect class an image
/// cannot show. Serials come from a process-wide counter and are never reused,
/// so a stale handle resolves to **nothing** rather than to a neighbour. That
/// is the same argument [`AtlasId`] makes about its pass tag, applied to the
/// other axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PartId(pub(super) u64);
