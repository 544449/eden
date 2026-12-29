//! A character's decoded geometry, as owned bytes a surface can upload.
//!
//! This module closes the last gap between the asset decoders and the window:
//! it takes an appearance word, resolves it to `.dat` geometry file ids,
//! fetches each one through [`AssetSource`](eden_store::AssetSource), walks its geoset array, and yields
//! [`CharacterGeometry`] — a value with no lifetimes, no GPU types and no
//! renderer vocabulary in its *name*.
//!
//! # Why the producer is here and not in the composition root
//!
//! **`eden-client` produces the geometry,
//! `eden-cli` carries it without naming it, `eden-render` consumes it.**
//!
//! The crate boundaries govern which `eden-assets` types **`eden-render` may
//! name**, and `eden-cli` is not in `eden-assets`' consumer set at all. This is
//! the standing answer for the crate in the middle: a crate may *carry* a value
//! of a type it cannot name by binding it with inference, destructuring it, and
//! forwarding it. That is exactly what [`CharacterGeometry::part`] is shaped
//! for — it hands back a tuple whose first element is an `eden-assets` type, and
//! the composition root writes `let (desc, vertices, indices, min, max) = …` and
//! passes them straight to `eden_render::Scene::load`. No `use`, no annotation,
//! no turbofish, so `eden-cli`'s source never contains the identifier.
//!
//! The same split holds elsewhere: `eden-ui` renders
//! [`crate::PregameCharacters`]; the client owns the subject and the outer layer
//! consumes it.
//!
//! The two rejected alternatives are recorded so they are not reinvented.
//! Granting `eden-cli → eden-assets` is refused because the allow-list is
//! **crate-level**: it would also admit `Geoset`, `Geosets`, `VertexLayout`,
//! `ResolvedModel`, `ModelPart` and `AtexImage`, permanently widening the
//! composition root to buy one call. A **trait** is refused because a trait
//! must be *in scope to be called*, which reintroduces the naming requirement it
//! exists to remove.
//!
//! # The failure policy, which is the load-bearing half
//!
//! Implemented here rather than left to the caller: *a missing asset, an
//! unresolvable part, or a decode error degrades to drawing nothing and reports
//! why; it must never fault the process and never draw a placeholder that could
//! be mistaken for a real character.*
//!
//! So the split is:
//!
//! | Failure | Result |
//! |---|---|
//! | the chain will not open, the composite data file is unreadable or will not parse, the appearance will not resolve | [`GeometryError`] — nothing about this character is known |
//! | one part's file is unreadable, is not an FFNA container, carries no `0x0FA0` chunk, or its geoset array will not walk | a `WARN` naming the file id and the reason, and the part is **skipped** |
//!
//! A model every one of whose parts was skipped is an **empty**
//! [`CharacterGeometry`], not an error: the parts that did decode are still
//! worth drawing, and the caller decides what an empty subject means. `eden-cli`
//! falls back to the placeholder prism, which is visibly a prism and so cannot
//! be mistaken for a character.
//!
//! # What this does not do
//!
//! No skinning, no pose and no axis conversion. The vertex block crosses
//! **raw**, in the game's own space, and `min`/`max` are game world-space floats
//! computed from that same block (`eden-render`'s `mesh` module,
//! *"the bytes are bound raw"*).
//!
//! It does handle material and texture: this module parses the model's
//! material section to answer *which composite slot each geoset samples*
//! (`layer_slot`) and runs the CPU compositor to produce the texels for each
//! slot (`build_atlases`). Neither is a
//! *rendering* decision — no format, no filter, no sampler, and nothing that
//! names a GPU type — which is why they sit here and not in `eden-render`. The
//! renderer must not decide which atlas a part samples, and this is the module
//! that can.

use eden_assets::composite::{DataError, ResolveError, WornPiece};
use eden_assets::model::MeshDesc;
use eden_store::StoreError;

use crate::pregame::CharacterCard;

mod atlas;
mod body_colours;
mod character;
pub(crate) mod cloth_part;
mod material;
mod model;
mod runtime_form;
pub(crate) mod seams;
#[cfg(test)]
pub(crate) mod tests;

pub(crate) use atlas::{
    SceneImage, SourceImage, build_atlases_with, emblem_atlas, load_rgba, load_rgba_timed,
    load_scene_image,
};
pub(crate) use body_colours::colours_for as body_colours_for;
pub use body_colours::load_from_exe as load_body_colours;
pub(crate) use character::shown_pieces;
pub use character::{load_character, load_npc_character, load_summary_character};
pub(crate) use material::BlendInputs;
#[cfg(test)]
pub(crate) use model::load_model_parts;
pub(crate) use model::{
    ADDITIONAL_FILES_CHUNK_ID, BinaryAmat, SOUND_TABLE_CHUNK_ID, decode_model_parts,
    load_collision_geosets, load_model_parts_with, load_model_physics, model_emitter_records,
};
pub(crate) use runtime_form::{
    FormError, RuntimeForm, fetch, fetch_runtime_form, fetch_runtime_form_keeping,
};

/// The appearance word the pregame surface draws when no character record has
/// supplied one.
///
/// **The developer default, and nothing more.** It is what
/// [`appearance_of`] answers for `None` — no character chosen — and it draws
/// profession 1, race 0, sex 0, every style index 0, with no worn armour. A
/// card that *does* supply a word supersedes it entirely;
/// [`crate::CharacterCard::appearance_word`] carries the decoded one, so this
/// constant is a fallback rather than the only route.
///
/// The raw 62-byte appearance blob is a fingerprint and never reaches this
/// crate; the decoded word does.
///
/// `1 << 20` and not `0`: profession `0` does not resolve. Same word
/// `eden-render`'s test draws, so the two paths are looking at the same
/// character.
pub const PREGAME_APPEARANCE_WORD: u32 = 1 << 20;

/// The constructor flags word. Only bit 0 is read, and it selects the skeleton.
pub const PREGAME_CTOR_FLAGS: u32 = 0;

/// One part as [`CharacterGeometry::part`] hands it over: a descriptor, the
/// geoset's vertex block, one LOD's indices, the box in game world space,
/// **which composite atlas slot this geoset's material samples**, and **the
/// `.dat` file id of the texture it samples when that slot is not filled**.
///
/// The sixth value is a slot *index*, `0..=5`, and never a handle: the caller
/// looks it up in the map it built from [`CharacterGeometry::atlases`] and
/// passes the renderer's own `AtlasId`. `None` means the material names no
/// composited slot. The seventh is a `.dat` file id the caller looks up in the
/// map it built from [`CharacterGeometry::textures`], exactly as
/// [`ScenePart`](crate::ScenePart)'s seventh value is looked up.
///
/// **Both are reported and the caller resolves them in the client's own
/// order**, which [`CharacterGeometry::part`] documents: a *filled* blit slot
/// wins, and the base texture is the fallback. Neither value is suppressed by the
/// other, because the client's test is whether the slot is filled rather than
/// whether one is named.
///
/// **A named alias and not a bare tuple only because `clippy::type_complexity`
/// refuses the tuple.** It changes nothing for the caller: `eden-cli`
/// destructures the seven values with `let` and never writes this name, which
/// is the whole point of the shape (see the module docs).
pub type CharacterPart<'a> = (
    MeshDesc,
    &'a [u8],
    &'a [u8],
    [f32; 3],
    [f32; 3],
    Option<usize>,
    Option<u32>,
);

/// One finished composite atlas: which slot it is, and its `R8G8B8A8` texels.
///
/// **Every field is a scalar or a byte buffer**, so the composition root can
/// name this type and forward it to `eden_render::Scene::upload_atlas` without
/// naming an `eden-assets` type. [`Self::slot`] is the same index
/// [`CharacterPart`]'s sixth value carries, and joining them is the whole of
/// the mapping the caller performs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharacterAtlas {
    slot: usize,
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl CharacterAtlas {
    /// Which of the model's six blit-texture slots this atlas fills, `0..=5`.
    #[must_use]
    pub const fn slot(&self) -> usize {
        self.slot
    }

    /// Texels across.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Texels down.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// The texels: straight, un-premultiplied `R8G8B8A8`, `4 * width * height`
    /// bytes.
    #[must_use]
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }
}

/// One character's geometry: every part that decoded, as owned bytes.
///
/// Opaque on purpose. The parts come back through [`Self::part`] as a tuple,
/// which is what lets a crate that may not *name* `eden-assets` still carry and
/// forward the descriptor — see the module docs.
#[derive(Debug, Default)]
pub struct CharacterGeometry {
    pub(crate) parts: Vec<GeometryPart>,
    skipped: usize,
    /// The composite atlases this character's appearance produced, one per
    /// destination slot that any part blitted into. Empty when nothing
    /// composited, which draws the whole character flat rather than failing.
    atlases: Vec<CharacterAtlas>,
    /// Every base texture the decoded parts name, decoded once per distinct
    /// `.dat` file id, in first-named order.
    ///
    /// **The other branch of the client's three-way choice**, and the reason
    /// an NPC draws textured at all: an NPC is a model file id whose materials
    /// name no composited slot, so [`Self::atlases`] has nothing to give it.
    /// Empty is a valid state and draws the character flat, exactly as it drew
    /// before this existed.
    textures: Vec<crate::scene::geometry::SceneTexture>,
    /// The skeleton's action points in the rest pose the parts are posed
    /// with, `(id, position)` in table order (see [`Self::action_point`]). Empty
    /// without a skeleton.
    points: Vec<PlacedPoint>,
    /// Each of [`Self::points`]' directions, `(id, direction)`
    /// in the same order: `W[owner] · (0, 1, 0)`, unnormalised
    /// (`eden_assets::model::ActionCoords::direction`).
    point_directions: Vec<PlacedPoint>,
    /// What the seam weld did to these parts ([`seams`]).
    seam_weld: seams::SeamWeld,
    /// The skeleton's three bounding cylinders, `[radius, top, bottom]`
    /// (`eden_assets::model::collision::bounding_cylinders`,
    /// [`Self::bounding_cylinder`]). `None` without a skeleton.
    cylinders: Option<[[f32; 3]; 3]>,
    /// The cube maps the parts' `DX9S` techniques sample,
    /// decoded as a world agent's (`AgentModel::cubes`).
    cubes: Vec<crate::agent_model::model::CubeTexture>,
}

/// The bounding cylinder the model's bounding sphere takes its radius from
/// (slot 2).
pub const SPHERE_BOUND: usize = 2;

/// The action point the model's bounding sphere centres on: the one point with
/// this id (exactly one, or no sphere).
pub const SPHERE_POINT: u32 = 0x64b0_b3fa;

/// One action point placed in the rest pose: `(action point id, position)`.
pub(crate) type PlacedPoint = (u32, [f32; 3]);

/// One uploadable part: a geoset at one LOD, with its own bounding box.
///
/// `pub(crate)` because [`crate::scene::geometry`] holds the same value for a
/// scene model. It is the *same* thing — a geoset that decoded — and giving the
/// scene its own copy of this struct would give it its own copy of
/// [`load_model_parts`] with it.
#[derive(Debug)]
pub(crate) struct GeometryPart {
    pub(crate) desc: MeshDesc,
    /// The geoset's index in its model's geoset array (`Geoset::index`), for
    /// naming a part in a triage capture.
    pub(crate) geoset: u32,
    /// Which composite slot this geoset's material samples, `0..=5`, or `None`
    /// when it names none.
    ///
    /// **Per material layer, never per sub-model** — see `layer_slot`. It is
    /// stored per geoset because the material index is a geoset field, and two
    /// geosets of one model file routinely sample different slots: that is what
    /// puts skin on a face and armour on a chest inside the same part.
    pub(crate) atlas_slot: Option<usize>,
    /// The `.dat` file id of the texture this geoset's material samples at
    /// **layer 0**, or `None` when it names none that resolves.
    ///
    /// The layer's base texture: `eden-assets` yields the index and the table, and
    /// this is the file id the table's entry encodes. See
    /// [`base_texture_of`](material::base_texture_of) for what each `None` covers and for why layer
    /// 0 alone.
    ///
    /// **Consumed by both paths.** An unfilled blit slot falls to the base texture
    /// before it falls to white, and an NPC takes that middle branch on every layer
    /// it has; see [`CharacterGeometry::part`].
    pub(crate) base_texture: Option<u32>,
    /// The material's blend inputs: its first texture op and layer 0's
    /// sharp-cutout flag.
    ///
    /// **One field because they are one concept** — both come from the same
    /// layer, and every consumer wants both.
    pub(crate) blend: BlendInputs,
    /// The material's pass-0 stage program (`crate::part_stages`).
    pub(crate) stages: crate::part_stages::MaterialStages,
    /// This geoset's transform palette: **one matrix per vertex group, in
    /// group order, densely**, or `None` when no skeleton was available.
    ///
    /// `None` is a **valid state**, not a failure: the part draws at its model
    /// transform, exactly as it did before a palette existed. It is what a
    /// caller gets when the model has no skeleton file, when the skeleton chunk
    /// did not decode, and when the geoset's transform ids do not resolve
    /// against the pose — all three of which are logged with their reason, per
    /// this module's failure policy.
    ///
    /// **Twelve floats per group in the game's own order** — three rows of a 3×4,
    /// translation in each row's `.w` — which is byte-for-byte what
    /// `eden_render::mesh::PaletteMatrix` is. Nothing converts at the seam and
    /// no `eden-assets` type crosses it.
    pub(crate) palette: Option<Vec<[[f32; 4]; 3]>>,
    /// The geoset's whole vertex block, copied out of the fetched asset because
    /// the asset does not outlive the decode.
    pub(crate) vertices: Vec<u8>,
    /// The geoset's seam table, `[vertex index, key_a, key_b]`
    /// per record ([`seams`]); empty for most geosets.
    pub(crate) seams: Vec<[u32; 3]>,
    /// Exactly LOD 0's index range, so the caller does no arithmetic; the
    /// whole stored block when [`GeometryPart::lods`] is set.
    pub(crate) indices: Vec<u8>,
    /// With `ModelRig::keep_lods`, a geoset whose LOD 1 or 2 is stored
    /// apart: each LOD's `(first index, count)` in `indices`.
    pub(crate) lods: Option<[(u32, u32); 3]>,
    pub(crate) min: [f32; 3],
    pub(crate) max: [f32; 3],
}

impl CharacterGeometry {
    /// How many parts decoded and are ready to draw.
    #[must_use]
    pub fn len(&self) -> usize {
        self.parts.len()
    }

    /// Whether nothing decoded.
    ///
    /// **A valid state, not an error** — see the module docs on the failure
    /// policy. A caller that draws nothing on `true` is doing the right thing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// How many parts were skipped: fetched-and-refused, or never fetched.
    ///
    /// Reported rather than folded into the length, because *"eight of nine
    /// parts drew"* and *"eight parts drew"* are different findings and only the
    /// first one says a decoder is incomplete.
    #[must_use]
    pub fn skipped(&self) -> usize {
        self.skipped
    }

    /// The union of every decoded part's bounding box, in game world space.
    ///
    /// `None` when nothing decoded. Diagnostic only -- `eden_render::Scene`
    /// computes its own union from the boxes it is handed, so this is a second
    /// reading of the same numbers for a log line, not an input to the camera.
    #[must_use]
    pub fn union_bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        union_bounds(&self.parts)
    }

    /// One part: its descriptor, its vertex block, its indices, its bounding
    /// box in game world space, its composite atlas slot, and the `.dat` file id
    /// of the texture it samples.
    ///
    /// The first five values are `eden_render::Scene::load`'s geometry
    /// arguments, in order, so a caller destructures and forwards. The sixth is
    /// **not** forwarded directly: it is a slot index the caller joins against
    /// [`CharacterGeometry::atlases`] to get the renderer's own handle. The
    /// seventh is joined the same way against [`CharacterGeometry::textures`].
    ///
    /// # The two texture values are resolved in the CLIENT'S order, and that
    /// ordering is the caller's to apply
    ///
    /// Each layer is resolved three ways: the composite atlas of its slot
    /// (`slot <= 5`) when that slot is filled; else the model's base texture at
    /// its index, when the index is inside the table; else white.
    ///
    /// So the sixth value wins over the seventh, and a caller that reversed
    /// them would put a model's own texture over a composited one — which dyes
    /// nothing and breaks the player path that already works.
    ///
    /// **The *"bound"* test is a lookup and not a slot comparison**, and that
    /// is the half a two-way reading loses: a material may name a slot no
    /// atlas fills — every source image refused, a binary-dialect model — and
    /// the client falls through to the base texture when it does. A caller that
    /// short-circuits on `slot.is_some` leaves such a part untextured, which is
    /// a missing texture rather than a wrong one and so is a divergence nobody
    /// can see. `eden-cli`'s `part_texture` writes it as two lookups for
    /// exactly this reason.
    ///
    /// **On an NPC the sixth value is vacuous and the seventh is the answer.**
    /// An NPC resolves to one model file id whose materials name no composited
    /// slot, so nothing fills a blit slot and every geoset takes its own base
    /// texture. Both are still reported, for the reason [`crate::ScenePart`]
    /// gives about the mirrored case.
    ///
    /// `None` past the end. Not a bare tuple: an indexing return would be the
    /// only panicking path in this crate's production code, and
    /// `clippy::indexing_slicing` is denied workspace-wide. Loop `for i in
    /// 0..g.len` and the `None` arm is unreachable.
    #[must_use]
    pub fn part(&self, index: usize) -> Option<CharacterPart<'_>> {
        let part = self.parts.get(index)?;
        Some((
            part.desc,
            &part.vertices,
            &part.indices,
            part.min,
            part.max,
            part.atlas_slot,
            part.base_texture,
        ))
    }

    /// Part `index`'s alpha test, as
    /// `crate::agent_model::AgentModel::part`'s eighth value (the material's
    /// cut-out: hair strands, fringes). A separate accessor for the reason
    /// [`Self::palette`] gives.
    #[must_use]
    pub fn part_alpha_test(
        &self,
        index: usize,
    ) -> Option<crate::map_content::geometry::PartAlphaTest> {
        self.parts
            .get(index)
            .map(|part| crate::map_content::geometry::alpha_test_of(part.blend))
    }

    /// Part `index`'s picked `DX9S` technique, when its
    /// material has one, as `crate::agent_model::AgentModel::part_dx9s` and
    /// [`crate::SceneGeometry::part_dx9s`] answer it: the client draws it
    /// instead of the `GRSN` passes.
    #[must_use]
    pub fn part_dx9s(&self, index: usize) -> Option<&crate::dx9s_material::Dx9sTechnique> {
        self.parts
            .get(index)
            .and_then(|part| part.stages.dx9s())
            .map(AsRef::as_ref)
    }

    /// Part `index`'s pass-0 stage program under the
    /// mod2x latch, as `crate::agent_model::AgentModel::part_stages` answers
    /// a world agent's: the material's layers (a metal's shine, a second
    /// texture) that the client draws, not the base texture alone.
    #[must_use]
    pub fn part_stages(
        &self,
        index: usize,
        mod2x: bool,
    ) -> Option<Result<&crate::part_stages::PartStages, crate::part_stages::PartStagesRefusal>>
    {
        self.parts.get(index).map(|part| part.stages.get(mod2x))
    }

    /// Part `index`'s blend, depth rule, band and cull,
    /// as `crate::agent_model::AgentModel::part_state`.
    #[must_use]
    pub fn part_state(&self, index: usize) -> Option<crate::map_content::geometry::PartDrawState> {
        self.parts
            .get(index)
            .map(|part| crate::map_content::geometry::draw_state_of(part.blend))
    }

    /// One part's transform palette: **one matrix per vertex group, in group
    /// order**, or `None` when the part draws unskinned.
    ///
    /// `index` is the same index [`Self::part`] takes, so a caller loops once
    /// and asks both. The value goes straight to `eden_render::MeshDraw`'s
    /// `palette` field — it is `[[f32; 4]; 3]`, which is byte-for-byte
    /// `eden_render::mesh::PaletteMatrix`, so **nothing converts and no
    /// `eden-assets` type crosses the boundary.**
    ///
    /// # A SEPARATE ACCESSOR, NOT AN EIGHTH ELEMENT OF [`CharacterPart`]
    ///
    /// Deliberate, and it is the difference between an additive change and a
    /// breaking one. [`CharacterPart`] is a tuple the composition root
    /// destructures positionally — `let (desc, vertices, indices, min, max,
    /// slot, texture) = …` — so **its arity is part of `eden-cli`'s source**.
    /// Widening it would break that `let` in a crate this one cannot see. An
    /// accessor breaks nobody and the caller opts in when it wants skinning.
    ///
    /// `None` for a part index past the end, and `None` for a part that has no
    /// palette — the two are deliberately the same answer, because both mean
    /// *"draw this at its model transform"* and no caller can act on the
    /// difference. `rest_pose` is where the distinction is logged.
    #[must_use]
    pub fn palette(&self, index: usize) -> Option<&[[[f32; 4]; 3]]> {
        self.parts.get(index)?.palette.as_deref()
    }

    /// How many decoded parts carry a palette.
    ///
    /// Reported for the same reason [`Self::skipped`] is: *"seven of seven
    /// parts are posed"* and *"seven parts drew"* are different findings, and
    /// only the first says the skeleton reached the geometry. A zero here with
    /// a non-zero [`Self::len`] is the signature of a character drawn
    /// unskinned, which is a **legitimate state that looks exactly like a
    /// working one in a still picture** — the bind pose is the identity, so
    /// nothing about the image distinguishes them.
    #[must_use]
    pub fn posed(&self) -> usize {
        self.parts
            .iter()
            .filter(|part| part.palette.is_some())
            .count()
    }

    /// Every base texture the decoded parts name, decoded once per distinct
    /// `.dat` file id.
    ///
    /// The caller uploads each one and builds the
    /// [`file_id`](crate::SceneTexture::file_id)-to-handle map [`Self::part`]'s
    /// seventh value is looked up in — the same join [`Self::atlases`] is one
    /// half of, with a different key.
    ///
    /// **[`crate::SceneTexture`], and it is deliberately not a second type.** A
    /// `.dat` record walked as ATEX and expanded to `R8G8B8A8`, keyed by the id
    /// a part names, is one thing whether a backdrop or a Charr authored it —
    /// the same argument [`crate::scene::geometry`] already makes for sharing
    /// `load_model_parts` and `load_rgba`. A `CharacterTexture` would be a
    /// second spelling for one referent, and it would oblige the composition
    /// root to keep a second copy of the upload helper as well.
    ///
    /// **Empty is a valid state, not a failure**: a character whose textures
    /// would not decode draws flat rather than not at all, which is this
    /// module's failure policy applied to texels instead of to vertices.
    #[must_use]
    pub fn textures(&self) -> &[crate::scene::geometry::SceneTexture] {
        &self.textures
    }

    /// The composite atlases this character's appearance produced.
    ///
    /// One per destination slot any part blitted into — in practice
    /// [`eden_assets::composite::TexBlitId::Skin`] and
    /// [`eden_assets::composite::TexBlitId::Armour`], since the emblem slot is
    /// a guild tabard and nothing in the pregame supplies one.
    ///
    /// **Empty is a valid state, not a failure**: a character whose sources
    /// would not decode draws flat rather than not at all, which is the same
    /// failure policy the geometry follows.
    #[must_use]
    pub fn atlases(&self) -> &[CharacterAtlas] {
        &self.atlases
    }

    /// The cube maps the parts' `DX9S` techniques sample
    /// (`AgentModel::cubes`' decode); empty when none does.
    #[must_use]
    pub fn cubes(&self) -> &[crate::agent_model::model::CubeTexture] {
        &self.cubes
    }

    /// Action point `id`'s first position, in the model space the parts are drawn in
    /// (the rest pose, unscaled). `None` when the skeleton defines no such point or
    /// there is no skeleton.
    #[must_use]
    pub fn action_point(&self, id: u32) -> Option<[f32; 3]> {
        self.points
            .iter()
            .find_map(|&(point, at)| (point == id).then_some(at))
    }

    /// What the seam weld did ([`seams::weld_seams`]).
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn seam_weld(&self) -> seams::SeamWeld {
        self.seam_weld
    }

    /// The direction that goes with [`Self::action_point`]'s position (its
    /// first), unnormalised, rest pose. `None` as [`Self::action_point`].
    #[must_use]
    pub fn action_point_direction(&self, id: u32) -> Option<[f32; 3]> {
        self.point_directions
            .iter()
            .find_map(|&(point, dir)| (point == id).then_some(dir))
    }

    /// A geometry with one action point and nothing else (a
    /// test fixture for the point's consumers).
    #[cfg(test)]
    pub(crate) fn with_action_point(id: u32, at: [f32; 3], direction: [f32; 3]) -> Self {
        Self {
            points: vec![(id, at)],
            point_directions: vec![(id, direction)],
            ..Self::default()
        }
    }

    /// The model's bounding cylinder `slot`: `[radius, top, bottom]`,
    /// model units (`−Z` up). `None` without a skeleton or past slot 2.
    #[must_use]
    pub fn bounding_cylinder(&self, slot: usize) -> Option<[f32; 3]> {
        self.cylinders?.get(slot).copied()
    }

    /// The model's bounding sphere:
    /// centre = the rest-pose [`SPHERE_POINT`] when the skeleton has exactly
    /// one, radius = [`SPHERE_BOUND`]'s cylinder radius. Assumed: the client
    /// reads the animated point; the doll's model is at its first frame, Eden's
    /// at rest.
    #[must_use]
    pub fn bounding_sphere(&self) -> Option<([f32; 3], f32)> {
        let mut found = self.points.iter().filter(|p| p.0 == SPHERE_POINT);
        let &(_, centre) = found.next()?;
        if found.next().is_some() {
            return None;
        }
        let [radius, ..] = self.bounding_cylinder(SPHERE_BOUND)?;
        Some((centre, radius))
    }
}

/// The union of every part's bounding box, in game world space.
///
/// `None` for an empty slice. Shared with [`crate::scene::geometry`], which
/// reports the same number about a scene model.
pub(crate) fn union_bounds(parts: &[GeometryPart]) -> Option<([f32; 3], [f32; 3])> {
    let mut iter = parts.iter();
    let first = iter.next()?;
    let mut min = first.min;
    let mut max = first.max;
    for part in iter {
        for axis in 0..3 {
            let (Some(lo), Some(hi)) = (min.get_mut(axis), max.get_mut(axis)) else {
                continue;
            };
            let (Some(part_lo), Some(part_hi)) = (part.min.get(axis), part.max.get(axis)) else {
                continue;
            };
            *lo = lo.min(*part_lo);
            *hi = hi.max(*part_hi);
        }
    }
    Some((min, max))
}

/// Ways a whole character can fail to reach the window.
///
/// Every variant here means **nothing about this character is known**. A
/// per-part failure is not in this enum: it is a `WARN` and a skip, per the
/// module docs.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum GeometryError {
    /// The asset chain could not be opened at all — no container, or no runtime
    /// to bind the file service to.
    #[error("the asset chain could not be opened")]
    Source {
        /// The store's own account of what failed.
        #[source]
        error: StoreError,
    },

    /// The composite data file — id 13290 — could not be fetched. Without it no
    /// appearance resolves to anything.
    #[error("the composite data file could not be fetched")]
    CompositeFetch {
        /// The store's own account of what failed.
        #[source]
        error: StoreError,
    },

    /// The composite data file was fetched and did not parse.
    #[error("the composite data file did not parse")]
    CompositeParse {
        /// Where the walk stopped.
        #[source]
        error: DataError,
    },

    /// The appearance word named a race, profession or base part the composite
    /// table does not have.
    #[error("the character's appearance did not resolve")]
    Resolve {
        /// Which of the resolver's four conditions fired.
        #[source]
        error: ResolveError,
    },
}

/// What a character load draws: a card's own appearance, or the developer
/// default when there is no card.
///
/// **The one place the fallback is chosen**, so that "no character record" is
/// a single decision rather than a `unwrap_or` repeated at every entry point.
/// The two arms differ in what they draw, and visibly: a real card resolves
/// the four base-body types *plus one part per worn armour piece*, and a
/// character with armour therefore decodes to more parts than the base body's
/// five. That count is the observable difference — see this module's tests.
///
/// An empty list is the same statement the base word makes: nothing is worn,
/// so the resolver returns the base composite types alone.
///
/// **This is also where the card's two parallel piece arrays are joined.**
/// [`CharacterCard::worn`] and [`CharacterCard::dye`] are the wire's own
/// split — one field of each `pieces[]` slot, and the other two — and
/// [`WornPiece`] is the pair.
///
/// The walk is over `worn` with the dye looked up **by index**, rather than a
/// `zip` of the two. The difference only shows on a card whose arrays
/// disagree, and it is the whole difference between the two failure modes: a
/// `zip` drops the *piece* when its dye is missing, so a hand-built card that
/// filled `worn` and left `dye` empty would silently lose its armour, while
/// this yields the piece undyed. Geometry is the thing that must not go
/// missing; a colour is decoration.
#[must_use]
pub fn appearance_of(card: Option<&CharacterCard>) -> (u32, Vec<WornPiece>) {
    match card {
        Some(card) => (
            card.appearance_word,
            card.worn
                .iter()
                .enumerate()
                .map(|(slot, &item_id)| WornPiece {
                    item_id,
                    dye: card.dye.get(slot).copied(),
                })
                .collect(),
        ),
        None => (PREGAME_APPEARANCE_WORD, Vec::new()),
    }
}
