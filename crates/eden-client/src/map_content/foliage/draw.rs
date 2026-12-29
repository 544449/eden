//! Scattered foliage, turned into drawable geometry: a placement resolved
//! to a model file, oriented as the game shows it, and baked into world
//! space.
//!
//! # The joins
//!
//! [`super`] generates placements. Three joins take a [`ScatteredProp`] to a
//! picture:
//!
//! | join | how |
//! |---|---|
//! | placement → layer | [`eden_foliage::LayerId`], carried through the scatter |
//! | layer + `model_index` → `.dat` id | the `Zones` variant-1 name table, decoded as an id pair |
//! | placement → orientation | [`calc_transform`] |
//!
//! # The grass (`mip == 0`)
//!
//! The mip-0 plants are drawn here too: a policy floored at mip 1 shows a
//! map's bushes and trees and **no grass at all**. Each placement is its own
//! part at scale 1, all in one material state (`cluster_blend`: alpha test,
//! blend, band 10, two-sided), with its model's own layers for colour. **Not
//! reproduced**: the shared grass atlas. The grass is lit per pixel from the
//! chunk's light texture: Eden samples the terrain bake at the fragment
//! (`eden-render` `mesh.frag` `game_cluster_light`) and, in BAKED mode only,
//! scales its sun by it.
//!
//! The mip 1..4 far fade is [`prop_fade_band`]. See [`calc_transform`] and
//! [`foliage_rotation`] for how the placement basis maps to Eden's model space,
//! which is assumed.

use std::collections::{BTreeMap, BTreeSet};

use eden_assets::map::water_shore::FileId;
use eden_assets::model::MeshDesc;
use eden_foliage::FoliageTables;
use eden_foliage::ScatteredProp;
use eden_math::v3::cross;
use eden_store::AssetSource;

use crate::geometry::{GeometryPart, load_model_parts_with};
use crate::map_content::geometry::read_vec3;
use crate::map_content::geometry::{PartAlphaTest, PartDrawState, alpha_test_of, draw_state_of};
use crate::scene::geometry::SceneTexture;

use super::{FoliageTerrain, MapZones, load_map_foliage_named, scatter_map};

/// The grass population's mip: the layers with `mip == 0`.
pub const GROUND_MIP: u32 = 0;

/// The per-mip keep tables.
const KEEP_A: [u32; 5] = [1920, 4416, 7296, 12288, 15360];
/// See [`KEEP_A`].
const KEEP_B: [u32; 5] = [96, 192, 384, 768, 1536];
/// See [`KEEP_A`].
const KEEP_C: [u32; 5] = [4, 1, 1, 1, 1];
/// A mip-0 chunk, world units.
const CHUNK: u32 = 96;

/// The grass's fade band inside its keep radius (a distance ramp, applied per
/// plant).
pub const CLUSTER_FADE: u32 = 768;

/// The 2-D distance past which a scattered plant of `mip` is not drawn (the
/// grass fades over the last [`CLUSTER_FADE`] before it). Integer arithmetic.
/// At zone detail 2: 7968 (grass), 8832, 14592, 24576, 30720. Under this run's
/// zone detail.
#[must_use]
pub fn keep_radius(mip: u32) -> Option<u32> {
    keep_radius_at(mip, crate::map_content::detail::zone_detail())
}

/// [`keep_radius`] under the zones' fade multiplier `detail`.
#[must_use]
pub fn keep_radius_at(mip: u32, detail: u32) -> Option<u32> {
    let at = usize::try_from(mip).ok()?;
    let (a, b, c) = (*KEEP_A.get(at)?, *KEEP_B.get(at)?, *KEEP_C.get(at)?);
    let (scale, divisor, unit) = if mip == GROUND_MIP {
        // The grass's own expression: `1920 << (detail > 1)`, over 96.
        (u32::from(detail > 1).checked_add(1)?, CHUNK, CHUNK)
    } else {
        (1, b, CHUNK.checked_shl(mip)?)
    };
    let chunks = a
        .checked_mul(scale)?
        .checked_mul(detail)?
        .checked_div(divisor)?
        .checked_add(c)?
        .checked_sub(1)?;
    unit.checked_mul(chunks)
}

/// The far-fade margin per the layer record's impostor class; a class above 2
/// takes entry 1.
const IMPOSTOR_MARGIN: [u32; 3] = [500, 1000, 2000];

/// The 2-D distance where a mip 1..4 prop starts its far fade: `v = KEEP_A[mip] ·
/// detail` (mip 0: `3840 · detail` above detail 1), then `max(v / 2, v −
/// IMPOSTOR_MARGIN[class])`, `u32`. At zone detail 2 it is the keep radius less the
/// margin. Under the zones' fade multiplier `detail`.
#[must_use]
pub fn prop_fade_start_at(mip: u32, impostor_class: u32, detail: u32) -> Option<u32> {
    let a = if mip == GROUND_MIP && detail > 1 {
        KEEP_A.first()?.checked_mul(2)?
    } else {
        *KEEP_A.get(usize::try_from(mip).ok()?)?
    };
    let v = a.checked_mul(detail)?;
    let class = if impostor_class < 3 {
        impostor_class
    } else {
        1
    };
    let margin = *IMPOSTOR_MARGIN.get(usize::try_from(class).ok()?)?;
    // Unsigned (a wrap picks the wrapped value).
    Some((v >> 1).max(v.wrapping_sub(margin)))
}

/// The band over which a mip 1..4 prop fades out before its keep radius:
/// opacity is `clamp((end − d) / (end − start), 0, 1)` past `start`
/// ([`prop_fade_start_at`]), `end` = [`keep_radius`]. `None` for the grass (its
/// own fade, [`CLUSTER_FADE`]).
#[must_use]
pub fn prop_fade_band(mip: u32, impostor_class: u32) -> Option<u32> {
    if mip == GROUND_MIP {
        return None;
    }
    let detail = crate::map_content::detail::zone_detail();
    keep_radius_at(mip, detail)?
        .checked_sub(prop_fade_start_at(mip, impostor_class, detail)?)
        .filter(|band| *band > 0)
}

/// The geometry flag bit that makes a grass model sway.
pub const CLUSTER_SWAY_FLAG: u32 = 0x1000;

/// The grass material's one stage op (tex op 7):
/// `GEQUAL 0x01` plus `SRCALPHA/INVSRCALPHA`.
const CLUSTER_TEX_OP: u32 = 7;

/// The grass material's sort order: the painter-sorted band.
const CLUSTER_SORT_ORDER: u8 = 10;

/// The material every grass plant draws with: op 7, band 10, depth written,
/// two-sided.
#[must_use]
pub(crate) const fn cluster_blend() -> crate::geometry::BlendInputs {
    crate::geometry::BlendInputs {
        op: Some(CLUSTER_TEX_OP),
        sharp_cutout: false,
        band: CLUSTER_SORT_ORDER,
        depth_write_off: false,
        cull: eden_assets::material::Cull::None,
    }
}

/// What may be drawn, and how much of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoliagePolicy {
    /// The finest mip to scatter.
    ///
    /// Placement runs from mip `4` down to this; `0` is the grass.
    pub min_mip: u32,
    /// The most vertex plus index bytes to bake, across every placement.
    ///
    /// Placements are taken in scatter order — coarse mips first, which is the
    /// order the whole-map population places them in — until the next one would exceed
    /// this. Coarse-first matters here in a way it does not for authored
    /// props: mip 4 is the big trees, so a budget that runs out drops the
    /// undergrowth and keeps the canopy, which is the degradation a person
    /// looking at the map would choose.
    pub max_baked_bytes: usize,
}

impl Default for FoliagePolicy {
    /// Every mip, 256 MiB — the same ceiling
    /// [`crate::map_content::geometry::PropPolicy`] carries.
    ///
    /// The same number as the props budget. It is a guard against an unbounded
    /// allocation rather than a tuned throttle, and
    /// [`FoliageOutcome::budget_spent`] says plainly when it bit.
    fn default() -> Self {
        Self {
            min_mip: GROUND_MIP,
            max_baked_bytes: 256 * 1024 * 1024,
        }
    }
}

/// What happened to one map's foliage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoliageOutcome {
    /// The map file id.
    pub file_id: u32,
    /// Placements the scatter generated at `min_mip` and above.
    pub placements: usize,
    /// Placements whose geometry was baked and will draw.
    pub placements_drawn: usize,
    /// Distinct model file ids the drawn placements name.
    pub models: usize,
    /// Distinct model file ids that would not fetch or decode.
    pub models_refused: usize,
    /// Placements whose model is one of [`Self::models_refused`].
    ///
    /// Carried so the counters **close**: `placements_drawn +
    /// unresolved_names + placements_refused_model + placements_emitted`
    /// accounts for every placement unless [`Self::budget_spent`].
    pub placements_refused_model: usize,
    /// Placements at mip 1..4 whose model draws no geoset (it has none, or
    /// its default state hides them all) but emits (scattered rain, snow and
    /// splash): they reach `PropEffects`, not the bake. A plant that does both
    /// is one of [`Self::placements_drawn`] alone.
    pub placements_emitted: usize,
    /// Entries in the `Zones` variant-1 name table.
    pub name_entries: usize,
    /// Placements whose name index was outside the table, whose entry was not
    /// an encoded id pair, or whose [`LayerId`](eden_foliage::LayerId) did
    /// not resolve.
    ///
    /// **Range-checked here because nothing upstream does it.**
    /// `ZoneLayer::model_name_base` indexes a *different chunk*, so
    /// `eden_assets::map::zones` carries it raw by design and this is the
    /// caller that holds the table.
    pub unresolved_names: usize,
    /// Distinct base textures the drawn parts name.
    pub textures_named: usize,
    /// Of [`Self::textures_named`], how many decoded to `R8G8B8A8`.
    pub textures_decoded: usize,
    /// Of [`Self::textures_named`], how many did not resolve to a decodable
    /// ATEX. `textures_decoded + textures_refused == textures_named`.
    pub textures_refused: usize,
    /// Parts whose material asks for an alpha test — the CUT-OUTS.
    ///
    /// The same counter [`crate::map_content::geometry::PropsOutcome::parts_cut_out`]
    /// carries, and it matters more here: **foliage is the population the
    /// cut-out exists for.** [`Self::parts_op_unread`] is what says which kind
    /// of zero a zero here is.
    pub parts_cut_out: usize,
    /// Parts whose material yielded **no `texOps[0]` at all**.
    ///
    /// The same counter, and the same argument, as
    /// [`crate::map_content::geometry::PropsOutcome::parts_op_unread`] — whose docs
    /// carry the argument. A map that cuts out nothing can do so because Eden
    /// read no op for its materials, or because the ops it read ask for no
    /// test; this counter is what tells the two apart.
    pub parts_op_unread: usize,
    /// Vertex plus index bytes baked.
    pub baked_bytes: usize,
    /// Whether the budget stopped the walk.
    pub budget_spent: bool,
    /// Why nothing was loaded, or `None`.
    pub skipped: Option<&'static str>,
}

/// One placement of a [`FoliageTemplate`]: its model-to-world rows and the
/// world box its transformed vertices span.
#[derive(Debug, Clone)]
struct FoliagePart {
    /// Index into [`MapFoliage`]'s templates.
    template: usize,
    /// [`MapFoliage::part_transform`].
    transform: [[f32; 4]; 3],
    min: [f32; 3],
    max: [f32; 3],
    /// [`MapFoliage::part_sway_origin`]: the plant's origin (its
    /// translation) when it sways.
    sway_origin: Option<[f32; 3]>,
    /// [`MapFoliage::part_prop_fade`]: per placement, as its layer's
    /// impostor class picks it.
    prop_fade: Option<u32>,
    /// [`MapFoliage::part_occluder`]: per placement (its layer and model).
    occluder: Option<crate::props::occlusion::FoliageOccluder>,
}

/// One model geoset at one mip, in MODEL space: uploaded once, drawn once
/// per placement under its [`FoliagePart::transform`] (a
/// world-space bake per placement was most of the load).
#[derive(Debug, Clone)]
struct FoliageTemplate {
    desc: MeshDesc,
    vertices: Vec<u8>,
    indices: Vec<u8>,
    min: [f32; 3],
    max: [f32; 3],
    base_texture: Option<u32>,
    /// The alpha test this plant's material asks for, or `None`.
    ///
    /// **This is the field that makes a leaf a leaf.** A plant is a handful of
    /// crossed quads whose shape lives entirely in its texture's alpha, so
    /// without this every one of them draws as a stack of rectangles. Resolved
    /// by `alpha_test_of` from the model's `texOps[0]`, per PART and never
    /// per placement — scattering one fern 400 times cannot change what a fern
    /// is shaped like.
    alpha_test: PartAlphaTest,
    /// Whether the material yielded **no `texOps[0]` at all**, as against an
    /// op that asks for no test. [`FoliageOutcome::parts_op_unread`] is the
    /// count; [`Self::alpha_test`] is `None` for both causes and cannot say
    /// which. It does not cross the seam — a draw is identical either way.
    op_unread: bool,
    /// [`MapFoliage::part_state`].
    state: PartDrawState,
    /// [`MapFoliage::part_stages`].
    stages: crate::part_stages::MaterialStages,
    /// [`MapFoliage::part_keep_radius`].
    keep_radius: Option<u32>,
    /// [`MapFoliage::part_keep_fade`].
    keep_fade: Option<u32>,
    /// Whether its placements run the cluster sway (mip 0, the model's
    /// [`CLUSTER_SWAY_FLAG`], the weight's UV set).
    sways: bool,
    /// [`MapFoliage::part_mip`].
    mip: u32,
    /// [`MapFoliage::part_lods`]: a mip 1..4 geoset's LOD ranges in
    /// `indices`, kept whole; `None` = `indices` is LOD 0 alone.
    lods: Option<[(u32, u32); 3]>,
}

impl FoliageTemplate {
    /// LOD 0 alone, the head of a block kept whole (`lods`).
    fn lod0(&self) -> Option<(MeshDesc, &[u8])> {
        match self.lods {
            Some([(_, n0), ..]) => Some((
                MeshDesc {
                    index_count: n0,
                    ..self.desc
                },
                self.indices
                    .get(..usize::try_from(n0).ok()?.checked_mul(2)?)?,
            )),
            None => Some((self.desc, &self.indices)),
        }
    }
}

/// One foliage part as [`MapFoliage::part`] hands it over.
///
/// Deliberately the same shape [`crate::map_content::geometry::PropPartRef`] has, so a
/// composition root draws foliage with the loop it already has for props.
pub type FoliagePartRef<'a> = (
    MeshDesc,
    &'a [u8],
    &'a [u8],
    [f32; 3],
    [f32; 3],
    Option<u32>,
    PartAlphaTest,
);

/// One map's drawable foliage: model-space templates and their placements.
#[derive(Debug, Default)]
pub struct MapFoliage {
    templates: Vec<FoliageTemplate>,
    parts: Vec<FoliagePart>,
    /// [`Self::part_origin`], index-aligned with `parts` by `add_instance`.
    origins: Vec<crate::map_content::geometry::PartOrigin>,
    textures: Vec<SceneTexture>,
    outcome: Option<FoliageOutcome>,
    min: [f32; 3],
    max: [f32; 3],
    /// The placements of the scattered models that emit (rain, snow, ground
    /// splashes, burning plants), run as prop effects
    /// ([`MapFoliage::effects`]).
    effects: crate::props::effects::PropEffects,
    /// Model id → its bounding cylinder 0's `(radius, top − bottom)`, for the
    /// distance LOD rule ([`MapFoliage::part_lods`]); only models with LODs.
    lod_sizes: BTreeMap<u32, (f32, f32)>,
}

impl MapFoliage {
    /// The scattered models of mip 1..4 that carry particle clouds or
    /// lightning, whether they draw a geoset too or not (rain, snow, ground
    /// splashes): a model emits whenever its file has clouds, and a mip-0 plant
    /// emits none;
    /// one instance per placement, each existing only inside its mip's keep
    /// radius ([`keep_radius`], [`crate::props::effects::PlacedEffect::keep`]).
    #[must_use]
    pub const fn effects(&self) -> &crate::props::effects::PropEffects {
        &self.effects
    }

    /// How many parts are ready to draw.
    #[must_use]
    pub fn len(&self) -> usize {
        self.parts.len()
    }

    /// Whether nothing decoded. **A valid state**: an interior authors no
    /// zones at all, and plenty of outdoor maps carry zones whose every layer
    /// is mip 0.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// What happened, drawn or not.
    #[must_use]
    pub fn outcome(&self) -> Option<FoliageOutcome> {
        self.outcome
    }

    /// The union of every drawn part's bounding box, in world space.
    #[must_use]
    pub const fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        (self.min, self.max)
    }

    /// One part, as `eden_render::Scene::load`'s geometry arguments, plus its
    /// texture id and **the alpha test that makes it a cut-out**.
    ///
    /// The seventh value is [`PartAlphaTest`] and a caller that drops it draws
    /// every plant as a stack of opaque rectangles — see
    /// [`crate::map_content::geometry::MapProps::part`], whose docs carry the whole
    /// argument, including why the framebuffer blend equation is deliberately
    /// not here. [`FoliageOutcome::parts_cut_out`] is the population.
    ///
    /// **The vertices are its template's, in MODEL space**; the part draws
    /// them under [`Self::part_transform`]. The box is the part's own, in
    /// world space.
    #[must_use]
    pub fn part(&self, index: usize) -> Option<FoliagePartRef<'_>> {
        let part = self.parts.get(index)?;
        let template = self.templates.get(part.template)?;
        let (desc, indices) = template.lod0()?;
        Some((
            desc,
            &template.vertices,
            indices,
            part.min,
            part.max,
            template.base_texture,
            template.alpha_test,
        ))
    }

    /// Part `index`'s model-to-world transform, three rows of a 3x4 (rotation
    /// times the placement's uniform scale, the position in `.w`).
    #[must_use]
    pub fn part_transform(&self, index: usize) -> Option<[[f32; 4]; 3]> {
        self.parts.get(index).map(|part| part.transform)
    }

    /// Which template part `index` draws: parts with the same template share
    /// one upload ([`Self::template`]).
    #[must_use]
    pub fn part_template(&self, index: usize) -> Option<usize> {
        self.parts.get(index).map(|part| part.template)
    }

    /// How many templates (model geosets at a mip) the parts draw.
    #[must_use]
    pub fn template_count(&self) -> usize {
        self.templates.len()
    }

    /// Template `index`'s model-space geometry and box, as [`Self::part`]
    /// hands a part's over, but its whole index block when it carries LODs
    /// (what is uploaded, [`Self::part_lods`]).
    #[must_use]
    pub fn template(&self, index: usize) -> Option<FoliagePartRef<'_>> {
        let template = self.templates.get(index)?;
        Some((
            template.desc,
            &template.vertices,
            &template.indices,
            template.min,
            template.max,
            template.base_texture,
            template.alpha_test,
        ))
    }

    /// Part `index`'s geoset LODs when its mip 1..4 geoset stores reduced
    /// ones (a model prop, under the distance rule): its whole
    /// index block, the three `(first index, count)` ranges in it, its
    /// placement and its model's bounding cylinder 0 `(radius, height)`.
    /// [`Self::part`] hands over LOD 0 alone.
    #[must_use]
    pub fn part_lods(&self, index: usize) -> Option<crate::map_content::geometry::PartLods<'_>> {
        let part = self.parts.get(index)?;
        let template = self.templates.get(part.template)?;
        let windows = template.lods?;
        let size = self.lod_sizes.get(&self.origins.get(index)?.model_id)?;
        let at = part.transform.map(|row| row[3]);
        Some(((template.desc, &template.indices), windows, Some(at), *size))
    }

    fn part_template_ref(&self, index: usize) -> Option<&FoliageTemplate> {
        self.templates.get(self.parts.get(index)?.template)
    }

    /// One part's blend equation, depth-write rule and render-queue band. The
    /// same contract as [`crate::map_content::geometry::MapProps::part_state`], whose
    /// docs carry why the three travel together.
    #[must_use]
    pub fn part_state(&self, index: usize) -> Option<PartDrawState> {
        self.part_template_ref(index).map(|template| template.state)
    }

    /// The 2-D distance from the eye past which this part's plant is not drawn
    /// ([`keep_radius`] of its placement's mip).
    #[must_use]
    pub fn part_keep_radius(&self, index: usize) -> Option<u32> {
        self.part_template_ref(index)
            .and_then(|template| template.keep_radius)
    }

    /// The band inside [`Self::part_keep_radius`] over which the grass fades
    /// out: [`CLUSTER_FADE`] for the mip-0 grass, `None` for the props of
    /// mip 1..4 (theirs is [`Self::part_prop_fade`]).
    #[must_use]
    pub fn part_keep_fade(&self, index: usize) -> Option<u32> {
        self.part_template_ref(index)
            .and_then(|template| template.keep_fade)
    }

    /// For a mip 1..4 prop: the band inside [`Self::part_keep_radius`] over
    /// which it fades out ([`prop_fade_band`]), measured from its placement
    /// origin; it is drawn transparent while below 1. `None`: the grass, or a
    /// band the tables do not give.
    #[must_use]
    pub fn part_prop_fade(&self, index: usize) -> Option<u32> {
        self.parts.get(index).and_then(|part| part.prop_fade)
    }

    /// For a mip 2..4 prop, the occlusion values of part `index`'s placement
    /// (used by the fade): its layer's radius and mip and its model's top and
    /// never-fade bit; every geoset of one placement carries the same. `None`:
    /// mip 0..1 (never tested), or a layer the zones do not resolve.
    #[must_use]
    pub fn part_occluder(&self, index: usize) -> Option<crate::props::occlusion::FoliageOccluder> {
        self.parts.get(index).and_then(|part| part.occluder)
    }

    /// The scatter mip of part `index`'s placement (`layer.mip`): 0 is the
    /// grass, 1..4 the props. A mip-`m` prop is binned in the
    /// `96 · 2^m`-unit zone chunk its origin falls in (the chunk culling).
    #[must_use]
    pub fn part_mip(&self, index: usize) -> Option<u32> {
        self.part_template_ref(index).map(|template| template.mip)
    }

    /// Whether part `index` is the mip-0 grass (tier 0, lit two-sided);
    /// the mip 1..4 plants are props.
    #[must_use]
    pub fn part_is_grass(&self, index: usize) -> bool {
        self.part_keep_fade(index).is_some()
    }

    /// For a plant that sways as grass (mip 0, geometry flag
    /// [`CLUSTER_SWAY_FLAG`], a second UV set for the weight): its origin,
    /// which is the translation of [`Self::part_transform`] and the sway's
    /// seed. `None`: the part does not sway.
    #[must_use]
    pub fn part_sway_origin(&self, index: usize) -> Option<[f32; 3]> {
        self.parts.get(index).and_then(|part| part.sway_origin)
    }

    /// One part's pass-0 stage program under the map's mod2x latch, as
    /// [`crate::map_content::geometry::MapProps::part_stages`].
    #[must_use]
    pub fn part_stages(
        &self,
        index: usize,
        mod2x: bool,
    ) -> Option<Result<&crate::part_stages::PartStages, crate::part_stages::PartStagesRefusal>>
    {
        self.part_template_ref(index)
            .map(|template| template.stages.get(mod2x))
    }

    /// One part's picked `DX9S` technique (`crate::dx9s_material`), when its
    /// material has one: as [`crate::map_content::geometry::MapProps::part_dx9s`].
    #[must_use]
    pub fn part_dx9s(&self, index: usize) -> Option<&crate::dx9s_material::Dx9sTechnique> {
        self.part_template_ref(index)
            .and_then(|template| template.stages.dx9s())
            .map(AsRef::as_ref)
    }

    /// Which model, placement and geoset part `index` was baked from; the
    /// origin's `instance` indexes the scattered placement list.
    #[must_use]
    pub fn part_origin(&self, index: usize) -> Option<crate::map_content::geometry::PartOrigin> {
        self.origins.get(index).copied()
    }

    /// Every distinct base texture the drawn parts name, decoded to
    /// `R8G8B8A8`, in first-named order.
    ///
    /// The same contract [`crate::map_content::geometry::MapProps::textures`] carries,
    /// through the same decoder: the caller uploads each and keys the handles
    /// by [`SceneTexture::file_id`], which is the sixth value
    /// [`Self::part`] hands over. **An id a part names and this list does not
    /// carry is a texture that would not decode** — there is deliberately no
    /// placeholder entry, because a bound-but-empty atlas draws opaque black
    /// instead of falling back to the flat colour.
    ///
    /// **Foliage is cutout geometry**: a leaf card is a quad whose shape
    /// lives in its texture's alpha, and bound without an alpha test each card
    /// draws as an opaque rectangle. The material op travels as the seventh
    /// value of [`Self::part`], and [`FoliageOutcome::parts_cut_out`] counts
    /// the parts it applies to. An id this list does not carry is a fallback
    /// and must not be given an empty atlas.
    #[must_use]
    pub fn textures(&self) -> &[SceneTexture] {
        &self.textures
    }
}

/// The basis pair `(A, B)` a placement's orientation is stored as.
///
/// `yaw` is [`ScatteredProp::yaw`], `flags` its [`ScatteredProp::model_flags`],
/// and `normal` the terrain geometry normal at the placement — `None` where the
/// ground query refused, which takes the flat default.
///
/// # The four arms
///
/// Branch order is
/// `0x8` → `0x4` → `0x20`, and **each arm falls back to the flat default when
/// its vectors degenerate** — which is why every arm here returns through the
/// private `flat` helper rather than producing a zero vector.
///
/// * **flat**: `A = (cos a, sin a, 0)`, special-cased to `(0, 1, 0)` at
///   `a == 0`; `B = (0, 0, -1)`.
/// * **`0x8`** — upright, yaw from the slope: `A = normalize(n.x, n.y, 0)`,
///   `B = (0, 0, -1)`.
/// * **`0x4`** — full lean onto the terrain normal:
///   `T = normalize(cross(n, (cos a, sin a, 0)))`,
///   `U = normalize(cross(T, n))`, then `A = (U.y, T.y, n.y)` and
///   `B = (U.z, T.z, n.z)`.
/// * **`0x20`** — partial lean: `n' = normalize(0.35·n + (0, 0, -0.65))`, then
///   as `0x4`.
///
/// ⚠ **The `a == 0` special case is not the limit of the general formula.**
/// `(cos 0, sin 0, 0)` is `(1, 0, 0)` and the special case substitutes
/// `(0, 1, 0)` — a quarter turn away. It is deliberate, continuous or not; the
/// `0x4`/`0x20` arms use the plain `(cos a, sin a, 0)`.
#[must_use]
pub fn calc_transform(yaw: f32, flags: u32, normal: Option<[f32; 3]>) -> ([f32; 3], [f32; 3]) {
    /// The flat default, which is also every arm's degenerate fallback.
    fn flat(yaw: f32) -> ([f32; 3], [f32; 3]) {
        let a = if yaw == 0.0 {
            [0.0, 1.0, 0.0]
        } else {
            [yaw.cos(), yaw.sin(), 0.0]
        };
        (a, [0.0, 0.0, -1.0])
    }

    let Some(n) = normal.filter(|n| n.iter().all(|c| f32::is_finite(*c))) else {
        return flat(yaw);
    };

    if flags & 0x8 != 0 {
        return match normalize([n[0], n[1], 0.0]) {
            Some(a) => (a, [0.0, 0.0, -1.0]),
            None => flat(yaw),
        };
    }

    // `0x4` and `0x20` differ only in the normal they lean onto.
    let leaned = if flags & 0x4 != 0 {
        Some(n)
    } else if flags & 0x20 != 0 {
        normalize([0.35 * n[0], 0.35 * n[1], (0.35 * n[2]) - 0.65])
    } else {
        return flat(yaw);
    };
    let Some(n) = leaned else { return flat(yaw) };

    let heading = [yaw.cos(), yaw.sin(), 0.0];
    let Some(t) = normalize(cross(n, heading)) else {
        return flat(yaw);
    };
    let Some(u) = normalize(cross(t, n)) else {
        return flat(yaw);
    };
    ([u[1], t[1], n[1]], [u[2], t[2], n[2]])
}

/// The model-to-world rotation a placement's basis pair describes, as its
/// three **columns**.
///
/// `world = position + scale · (col0·v.x + col1·v.y + col2·v.z)`, which is the
/// convention `crate::map_content::geometry`'s `bake_instance` applies to an authored
/// prop.
///
/// # Recovering the frame from the pair
///
/// `A` and `B` are the **Y and Z columns** of the orthonormal frame whose
/// **rows** are `[U; T; n]`; the X column is `cross(A, B)`. So the three basis
/// vectors come back out by reading *across*:
///
/// ```text
/// cX = cross(A, B)
/// U = (cX.x, A.x, B.x) T = (cX.y, A.y, B.y) n = (cX.z, A.z, B.z)
/// ```
///
/// and `n` is the terrain normal itself, which is what makes the lean arms of
/// [`calc_transform`] mean anything.
///
/// # The sign convention
///
/// The columns are `(-U, T, -n)`. At the flat default with `a == 0` that is
/// **the identity**, the rest pose of a prop; `(U, T, n)` would be a half turn
/// about Y, which stands every plant on its head and mirrors it. So `A` is the
/// model's `+y` and not its `+x`.
///
/// Assumed for the lean arms: every lean arm degenerates to the flat frame on
/// flat ground, so the rest pose does not settle the row/column reading of the
/// `0x4` arm.
#[must_use]
pub fn foliage_rotation(basis: ([f32; 3], [f32; 3])) -> [[f32; 3]; 3] {
    let (a, b) = basis;
    let cx = cross(a, b);
    // Columns `(-U, T, -n)`, read across the stored frame. Written out rather
    // than built as `U`, `T`, `n` and then negated, because the transposition
    // is the whole subtlety and a reader should see the indices.
    [
        [-cx[0], -a[0], -b[0]],
        [cx[1], a[1], b[1]],
        [-cx[2], -a[2], -b[2]],
    ]
}

/// `None` for a vector too short to have a direction.
fn normalize(v: [f32; 3]) -> Option<[f32; 3]> {
    let len_sq = v[0].mul_add(v[0], v[1].mul_add(v[1], v[2] * v[2]));
    if !len_sq.is_finite() || len_sq <= f32::EPSILON {
        return None;
    }
    let inv = len_sq.sqrt().recip();
    let out = [v[0] * inv, v[1] * inv, v[2] * inv];
    out.iter().all(|c| f32::is_finite(*c)).then_some(out)
}

/// The `.dat` file ids one map's zone-model name table decodes to.
///
/// # These entries are not filenames
///
/// They are two-`u16` encoded id pairs, exactly as the `Props`, `Water` and
/// `Shore` tables are — see [`FileId`]. The order the table is used in is
/// assumed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FoliageModelNames {
    ids: Vec<Option<u32>>,
}

impl FoliageModelNames {
    /// Decodes every entry of a parsed name table.
    #[must_use]
    pub fn from_names(names: &[String]) -> Self {
        let ids = names
            .iter()
            .map(|name| {
                let mut units = name.encode_utf16();
                match (units.next(), units.next(), units.next()) {
                    (Some(n0), Some(n1), None) => {
                        FileId::from_encoded_pair(n0, n1).map(FileId::get)
                    }
                    // Anything that is not exactly two units is not an encoded
                    // id, and there is nothing to fall back to: this table
                    // carries no readable paths.
                    _ => None,
                }
            })
            .collect();
        Self { ids }
    }

    /// How many entries the table held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Whether the table was absent or empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// The file id at a table index, or `None` when the index is outside the
    /// table or the entry is not an encoded pair.
    #[must_use]
    pub fn id(&self, index: usize) -> Option<u32> {
        self.ids.get(index).copied().flatten()
    }
}

/// An open asset chain that serves foliage.
///
/// **A third loader beside `MapLoader` and `SurfaceLoader`, and that is the
/// established shape rather than a new one.** `crate::map_content::textures::SurfaceLoader`
/// already exists for the same reason: `MapLoader` holds its
/// `ReadOnlyProvisioning` privately and exposes no source, so anything that is
/// not a method on it needs its own chain. Geometry, texturing and foliage also
/// fail independently — a map whose zones will not decode still has a ground —
/// and one loader returning all three would have to say which parts it managed.
///
/// **Must be constructed inside the composition root's tokio runtime, and must
/// not outlive it**, exactly as its two siblings must: the game servers' transport
/// binds to the current runtime.
#[derive(Debug)]
pub struct FoliageLoader {
    provisioning: eden_store::ReadOnlyProvisioning,
    /// The map file the last call read, so one load decompresses it once.
    memo: crate::map_content::memo::MapFileMemo,
    /// The scatter's tables (`super::installed_tables`);
    /// `None` scatters nothing.
    tables: Option<&'static FoliageTables>,
}

impl FoliageLoader {
    /// Opens the local container, falling back to the file service when there
    /// is no container at all.
    ///
    /// # Errors
    ///
    /// [`GeometryError`](crate::geometry::GeometryError)`::Source` if the
    /// container location cannot be resolved, or a container that is there will
    /// not open.
    pub fn open_or_network(
        root: Option<&std::path::Path>,
    ) -> Result<Self, crate::geometry::GeometryError> {
        let provisioning = eden_store::bootstrap_read_only_or_network(root)
            .map_err(|error| crate::geometry::GeometryError::Source { error })?;
        // No archive here; the container's recorded exe.
        let tables = super::installed_tables_in(None, Some(provisioning.source().as_ref()));
        Ok(Self {
            provisioning,
            memo: crate::map_content::memo::MapFileMemo::default(),
            tables,
        })
    }

    /// Opens a chain over a retail archive: no container, no network.
    ///
    /// # Errors
    ///
    /// [`GeometryError`](crate::geometry::GeometryError)`::Source` if the
    /// archive will not open or parse, including the retail client holding it
    /// open (Windows error 32).
    pub fn open_legacy_archive(
        path: &std::path::Path,
    ) -> Result<Self, crate::geometry::GeometryError> {
        let provisioning = eden_store::bootstrap_legacy_archive(path)
            .map_err(|error| crate::geometry::GeometryError::Source { error })?;
        Ok(Self {
            provisioning,
            memo: crate::map_content::memo::MapFileMemo::default(),
            tables: super::installed_tables(Some(path)),
        })
    }

    /// Eden's container (`root`, else the resolved one)
    /// first and `game_dat` behind it, either alone
    /// (`eden_store::bootstrap_container_then_legacy`, the pregame's chain).
    /// An ingested container holds each map in its head (runtime) form,
    /// which draws; an `-image` one holds stream 0, which does not draw yet
    /// ([`crate::map_content::geometry::MapLoader::open_legacy_archive`]'s docs). The
    /// foliage tables: the game executable beside `game_dat`, else its archive's,
    /// else the container's recorded executable ([`super::installed_tables_in`]).
    ///
    /// # Errors
    ///
    /// [`GeometryError`](crate::geometry::GeometryError)`::Source` if neither the container nor `game_dat`
    /// opens.
    pub fn open_container_then_legacy(
        root: Option<&std::path::Path>,
        game_dat: Option<&std::path::Path>,
    ) -> Result<Self, crate::geometry::GeometryError> {
        let provisioning = eden_store::bootstrap_container_then_legacy(root, game_dat)
            .map_err(|error| crate::geometry::GeometryError::Source { error })?;
        Ok(Self::from_provisioning(provisioning, game_dat))
    }

    /// Over a chain already provisioned
    /// (`eden_store::bootstrap_source`, a test's recording wrapper); the
    /// tables as [`Self::open_container_then_legacy`] finds them.
    #[must_use]
    pub fn from_provisioning(
        provisioning: eden_store::ReadOnlyProvisioning,
        game_dat: Option<&std::path::Path>,
    ) -> Self {
        let tables = super::installed_tables_in(game_dat, Some(&**provisioning.source()));
        Self {
            provisioning,
            memo: crate::map_content::memo::MapFileMemo::default(),
            tables,
        }
    }

    /// The head source's own name: `composite`, `arenanet`, or `gw-dat`.
    #[must_use]
    pub fn source_name(&self) -> &'static str {
        self.provisioning.source_name()
    }

    /// Loads one map's foliage out of the open chain, under the default policy.
    ///
    /// Total, exactly as [`load_map_foliage_models`] is.
    #[must_use]
    pub fn foliage(&self, file_id: u32) -> MapFoliage {
        self.foliage_with(file_id, &crate::load_progress::LoadProgress::new())
    }

    /// [`FoliageLoader::foliage`], reporting into `progress` and stopping early
    /// if it is cancelled (the result is then partial and meant to be dropped).
    #[must_use]
    pub fn foliage_with(
        &self,
        file_id: u32,
        progress: &crate::load_progress::LoadProgress,
    ) -> MapFoliage {
        load_map_foliage_models_with(
            &self
                .memo
                .source(self.provisioning.source().as_ref(), file_id),
            file_id,
            FoliagePolicy::default(),
            self.tables,
            progress,
        )
    }
}

/// The whole join: scatter one map's foliage and bake every placement at
/// `policy.min_mip` and above into world-space geometry.
///
/// **Total**, exactly as [`crate::map_content::geometry::load_props`] is: every failure
/// is a reason in [`FoliageOutcome::skipped`] or a counter, and nothing panics.
///
/// # Assumed orders
///
/// Two orderings decide which plant appears where, and both are assumed:
///
/// * **the entry order.** `super::MapZones::scatters` supplies
///   zones in file order and each zone's layers in file order.
///   This is load-bearing at retail seed-collision rates.
/// * **The order the name table is used in.**
///
/// A wrong answer to either puts the right *number* of the right *kind* of
/// plant in the right places and picks the wrong species. **No picture shows
/// that.**
#[must_use]
pub fn load_map_foliage_models(
    source: &dyn AssetSource,
    file_id: u32,
    policy: FoliagePolicy,
    tables: Option<&FoliageTables>,
) -> MapFoliage {
    load_map_foliage_models_with(
        source,
        file_id,
        policy,
        tables,
        &crate::load_progress::LoadProgress::new(),
    )
}

/// [`load_map_foliage_models`], reporting placements and textures into
/// `progress`. Without `tables` (the game's, from its
/// executable) nothing is scattered.
#[must_use]
pub fn load_map_foliage_models_with(
    source: &dyn AssetSource,
    file_id: u32,
    policy: FoliagePolicy,
    tables: Option<&FoliageTables>,
    progress: &crate::load_progress::LoadProgress,
) -> MapFoliage {
    let Some(tables) = tables else {
        return refuse(file_id, "no foliage tables (no Gw.exe beside Gw.dat)");
    };
    let Some((terrain, zones, names)) = load_map_foliage_named(source, file_id) else {
        return refuse(file_id, "no terrain, no map rect, or no zones");
    };
    let table = FoliageModelNames::from_names(&names);
    if table.is_empty() {
        return refuse(file_id, "no zone model-name table");
    }

    let map_zones = MapZones::from_chunk(&zones);
    if map_zones.is_empty() {
        return refuse(file_id, "no zone resolved to a definition");
    }
    let scatters = map_zones.scatters(terrain.rect());
    let placements = scatter_map(tables, &terrain, &scatters, policy.min_mip, progress);
    if progress.is_cancelled() {
        return refuse(file_id, "cancelled");
    }

    bake_placements(
        source,
        file_id,
        &terrain,
        &map_zones,
        &table,
        &placements,
        BakeRun { policy, progress },
    )
}

/// Resolves and bakes every placement.
///
/// Split out of [`load_map_foliage_models`] so that function stays inside the
/// workspace line limit, and because *selection* and *baking* fail for
/// different reasons.
#[expect(
    clippy::too_many_lines,
    reason = "one walk over the placements; the per-plant bake is already split out"
)]
fn bake_placements(
    source: &dyn AssetSource,
    file_id: u32,
    terrain: &FoliageTerrain,
    zones: &MapZones<'_>,
    table: &FoliageModelNames,
    placements: &[ScatteredProp],
    run: BakeRun<'_>,
) -> MapFoliage {
    use crate::load_progress::LoadStage;
    let BakeRun { policy, progress } = run;
    let mut out = MapFoliage {
        min: [f32::INFINITY; 3],
        max: [f32::NEG_INFINITY; 3],
        ..MapFoliage::default()
    };
    let mut models = BTreeSet::new();
    let mut refused_models = BTreeSet::new();
    let mut cache = BTreeMap::new();
    // (model, mip, geoset) -> its template in `out`.
    let mut templates: BTreeMap<(u32, u32, usize), usize> = BTreeMap::new();
    let mut unresolved = 0_usize;
    let mut refused_placements = 0_usize;
    let mut baked = 0_usize;
    let mut drawn = 0_usize;
    let mut budget_spent = false;
    let mut emitted = 0_usize;
    // Models that emit, and their placements, for `PropEffects`.
    let mut emitters = BTreeSet::new();
    let mut placed_effects = Vec::new();

    progress.begin(LoadStage::Foliage, placements.len());
    for (index, prop) in placements.iter().enumerate() {
        progress.advance_to(LoadStage::Foliage, index);
        if progress.is_cancelled() {
            break;
        }
        let Some(model_id) = resolve_model(zones, table, prop) else {
            unresolved = unresolved.saturating_add(1);
            continue;
        };
        if refused_models.contains(&model_id) {
            refused_placements = refused_placements.saturating_add(1);
            continue;
        }
        // Decoded once per distinct model and cloned per placement, exactly as
        // the prop bake does: a map placing thousands of plants from a few dozen
        // models pays a few dozen decodes.
        let (template, (model_sways, model_def)) = match cache.entry(model_id) {
            std::collections::btree_map::Entry::Occupied(held) => held.into_mut(),
            std::collections::btree_map::Entry::Vacant(slot) => {
                let mut parts = Vec::new();
                // `None`: a scattered plant is a RIGID prop, never posed. The
                // rig keeps its LODs and skeleton, and its clouds and
                // lightning.
                let mut rig = crate::props::animation::ModelRig {
                    keep_lods: true,
                    effects: true,
                    ..Default::default()
                };
                let loaded =
                    load_model_parts_with(source, model_id, None, &mut parts, Some(&mut rig));
                if let Err(reason) = loaded {
                    tracing::warn!(file_id, model_id, reason, "foliage model skipped");
                    refused_models.insert(model_id);
                    refused_placements = refused_placements.saturating_add(1);
                    continue;
                }
                let emits = !(rig.clouds.is_empty() && rig.lightnings.is_empty());
                if emits {
                    emitters.insert(model_id);
                }
                // No part: no geoset, or the default state hides them all.
                if !(parts.is_empty() && emits) {
                    models.insert(model_id);
                }
                if parts.iter().any(|part| part.lods.is_some()) {
                    // Bounding cylinder 0, as a prop's.
                    let c = rig
                        .skeleton
                        .as_deref()
                        .and_then(|s| eden_assets::model::collision::bounding_cylinders(s).ok())
                        .map_or(eden_assets::model::collision::DEFAULT_CYLINDER, |[c, ..]| c);
                    out.lod_sizes.insert(model_id, (c.radius, c.top - c.bottom));
                }
                slot.insert((parts, model_traits(&rig)))
            }
        };
        if prop.mip != GROUND_MIP && emitters.contains(&model_id) {
            placed_effects.push(emitter_placement(terrain, prop, (model_id, index)));
            if template.is_empty() {
                emitted = emitted.saturating_add(1);
                continue;
            }
        }

        // The bytes of the templates this placement adds: a geoset at a mip
        // is uploaded once, whatever its placements.
        let cost: usize = template
            .iter()
            .enumerate()
            .filter(|(geoset, _)| !templates.contains_key(&(model_id, prop.mip, *geoset)))
            .map(|(_, part)| part.vertices.len().saturating_add(lod0_bytes(part)))
            .fold(0, usize::saturating_add);
        if baked.saturating_add(cost) > policy.max_baked_bytes {
            budget_spent = true;
            break;
        }
        baked = baked.saturating_add(cost);
        drawn = drawn.saturating_add(1);

        // The normal is re-queried rather than carried out of the scatter.
        // `ScatterEnv::place_flags` returns only the verdict word -- and
        // `query_altitude` is a pure function of the heightfield, so asking twice
        // cannot disagree with asking once. It costs one ground solve per placed
        // plant, not per candidate.
        let normal = if prop.model_flags & 0x2C == 0 {
            // No lean arm reads it, so do not pay for it.
            None
        } else {
            terrain.geometry_normal([prop.position[0], prop.position[1]])
        };
        let rotation = foliage_rotation(calc_transform(prop.yaw, prop.model_flags, normal));

        let sways = prop.mip == GROUND_MIP && *model_sways;
        // The impostor class picks the far-fade margin.
        let class = zones
            .layer(prop.layer)
            .map_or(0, |layer| layer.impostor_class);
        // The layer's radius and the model's def, only where occlusion applies
        // (mip 2..4).
        let occluder = (prop.mip >= crate::props::occlusion::FOLIAGE_OCCLUDER_MIN_MIP)
            .then(|| zones.layer(prop.layer))
            .flatten()
            .map(|layer| crate::props::occlusion::FoliageOccluder {
                radius: layer.radius,
                mip: prop.mip,
                model: *model_def,
            });
        bake_plant(
            (&mut out, &mut templates),
            template,
            (prop, rotation, sways, class, occluder),
            (model_id, index),
        );
    }

    // A superseded load: its textures and emitters would be thrown away.
    if progress.is_cancelled() {
        return refuse(file_id, "cancelled");
    }
    if out.parts.is_empty() {
        out.min = [0.0; 3];
        out.max = [0.0; 3];
    }
    // After the bake, not during it: a placement dropped by the budget must not
    // have spent an archive read on a texture nothing draws. The same order and
    // the same shared decoder `load_prop_textures` uses.
    let tally = part_tally(&out);
    progress.advance_to(LoadStage::Foliage, placements.len());
    let (textures, textures_refused) = crate::load_progress::decode_textures_reporting(
        source,
        &tally.wanted,
        LoadStage::FoliageTextures,
        progress,
    );
    let textures_named = textures.len().saturating_add(textures_refused);
    out.textures = textures;
    let outcome = FoliageOutcome {
        file_id,
        placements: placements.len(),
        placements_drawn: drawn,
        models: models.len(),
        models_refused: refused_models.len(),
        placements_refused_model: refused_placements,
        placements_emitted: emitted,
        name_entries: table.len(),
        unresolved_names: unresolved,
        textures_named,
        textures_decoded: out.textures.len(),
        textures_refused,
        parts_cut_out: tally.cut_out,
        parts_op_unread: tally.op_unread,
        baked_bytes: baked,
        budget_spent,
        skipped: None,
    };
    report(outcome, out.parts.len());
    out.outcome = Some(outcome);
    if !placed_effects.is_empty() {
        tracing::debug!(
            file_id,
            models = emitters.len(),
            placements = placed_effects.len(),
            "scattered emitters"
        );
        out.effects = crate::props::effects::PropEffects::load(
            source,
            &placed_effects,
            crate::map_content::wind::MapWind::load(source, file_id),
        );
    }
    out
}

/// A scattered emitter's placement: the plant's own transform
/// (`calc_transform` and its scale, as [`bake_plant`] places a geoset), kept
/// within its mip's [`keep_radius`].
fn emitter_placement(
    terrain: &FoliageTerrain,
    prop: &ScatteredProp,
    (model_id, index): (u32, usize),
) -> crate::props::effects::PlacedEffect {
    let normal = if prop.model_flags & 0x2C == 0 {
        None
    } else {
        terrain.geometry_normal([prop.position[0], prop.position[1]])
    };
    let rotation = foliage_rotation(calc_transform(prop.yaw, prop.model_flags, normal));
    let s = prop.scale;
    let row = |i: usize| -> [f32; 4] {
        let at = |c: usize| rotation.get(c).and_then(|col| col.get(i)).copied();
        [
            s * at(0).unwrap_or(0.0),
            s * at(1).unwrap_or(0.0),
            s * at(2).unwrap_or(0.0),
            prop.position.get(i).copied().unwrap_or(0.0),
        ]
    };
    #[expect(clippy::cast_precision_loss, reason = "a keep radius in world units")]
    let keep = keep_radius(prop.mip).map(|r| r as f32);
    crate::props::effects::PlacedEffect {
        model_id,
        prop_index: index,
        root: eden_assets::model::PoseMatrix {
            rows: [row(0), row(1), row(2)],
        },
        // No keep radius for this mip: there is none past mip 4
        // (an instance that never exists).
        keep: Some(keep.unwrap_or(0.0)),
        chunk: Some(super::chunk_of(
            prop.mip,
            [prop.position[0], prop.position[1]],
        )),
    }
}

/// `(layer, model_index)` → the model's `.dat` file id.
///
/// The two-step the module docs name: [`LayerId`](eden_foliage::LayerId)
/// back to the definition layer, then `model_name_base + model_index` into the
/// name table.
fn resolve_model(
    zones: &MapZones<'_>,
    table: &FoliageModelNames,
    prop: &ScatteredProp,
) -> Option<u32> {
    let layer = zones.layer(prop.layer)?;
    let index = usize::try_from(layer.model_name_base)
        .ok()?
        .checked_add(usize::try_from(prop.model_index).ok()?)?;
    // The name index must land inside THIS layer's own run as well as inside
    // the table: `model_name_base` is a running counter over the whole chunk,
    // so an out-of-range `model_index` would otherwise silently name the next
    // layer's first plant.
    if usize::try_from(prop.model_index).ok()? >= layer.model_count() {
        return None;
    }
    table.id(index)
}

/// One decoded geoset as a template for `prop`'s mip, its vertices kept in
/// model space; `sways`: its placements run the cluster sway.
fn template_of(source: &GeometryPart, prop: &ScatteredProp, sways: bool) -> FoliageTemplate {
    // A grass plant takes the cluster material's test, blend, band and cull;
    // its colour stays its model's layers.
    let blend = if prop.mip == GROUND_MIP {
        cluster_blend()
    } else {
        source.blend
    };
    // A mip-0 plant (grass) uses LOD 0 alone; a mip 1..4 plant is a prop with
    // its LODs.
    let lods = source.lods.filter(|_| prop.mip != GROUND_MIP);
    let (desc, indices) = match (source.lods, lods) {
        (Some([(_, n0), ..]), None) => (
            MeshDesc {
                index_count: n0,
                ..source.desc
            },
            source
                .indices
                .get(..lod0_bytes(source))
                .unwrap_or(&source.indices),
        ),
        _ => (source.desc, source.indices.as_slice()),
    };
    FoliageTemplate {
        desc,
        vertices: source.vertices.clone(),
        indices: indices.to_vec(),
        min: source.min,
        max: source.max,
        base_texture: source.base_texture,
        // The material's, carried rather than derived: the same rule as
        // `base_texture` one line up.
        alpha_test: alpha_test_of(blend),
        op_unread: blend.op.is_none(),
        state: draw_state_of(blend),
        // The grass material is one pass: a grass plant drops its model's
        // later passes (and with them half its draws).
        stages: if prop.mip == GROUND_MIP {
            source.stages.first_pass_only()
        } else {
            source.stages.clone()
        },
        keep_radius: keep_radius(prop.mip),
        keep_fade: (prop.mip == GROUND_MIP).then_some(CLUSTER_FADE),
        sways: sways && source.desc.texcoord1_offset.is_some(),
        mip: prop.mip,
        lods,
    }
}

/// `part`'s LOD 0 index bytes: the head of its block when it keeps LODs.
fn lod0_bytes(part: &GeometryPart) -> usize {
    part.lods
        .and_then(|[(_, n0), ..]| usize::try_from(n0).ok()?.checked_mul(2))
        .map_or(part.indices.len(), |n| n.min(part.indices.len()))
}

/// `template` placed by `prop` under `rotation` (its columns): the transform
/// rows `world = position + scale · (rotation · v)` and the world box.
///
/// Normals take the same rows: the scale is uniform, so it changes a normal's
/// length and not its direction, and `mesh.frag` normalises.
///
/// The box is the extent of the TRANSFORMED vertices, never the source box
/// rotated: rotating a box and taking the extent of the result inflates it,
/// and an inflated box is a wrong camera. Read, not written: nothing is copied
/// per placement.
fn place(template: &FoliageTemplate, prop: &ScatteredProp, rotation: [[f32; 3]; 3]) -> FoliagePart {
    let s = prop.scale;
    let row = |i: usize| -> [f32; 4] {
        let at = |c: usize| rotation.get(c).and_then(|col| col.get(i)).copied();
        [
            s * at(0).unwrap_or(0.0),
            s * at(1).unwrap_or(0.0),
            s * at(2).unwrap_or(0.0),
            prop.position.get(i).copied().unwrap_or(0.0),
        ]
    };
    let transform = [row(0), row(1), row(2)];
    let apply = |v: [f32; 3]| -> [f32; 3] {
        transform.map(|r| r[0].mul_add(v[0], r[1].mul_add(v[1], r[2].mul_add(v[2], r[3]))))
    };

    let stride = usize::from(template.desc.stride.get());
    let position_at = usize::from(template.desc.position_offset);
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    let mut base = 0_usize;
    while let Some(vertex) = template.vertices.get(base..base.saturating_add(stride)) {
        if let Some(slot) = vertex.get(position_at..position_at.saturating_add(12)) {
            let world = apply(read_vec3(slot));
            for axis in 0..3 {
                if let (Some(lo), Some(hi), Some(v)) =
                    (min.get_mut(axis), max.get_mut(axis), world.get(axis))
                {
                    *lo = lo.min(*v);
                    *hi = hi.max(*v);
                }
            }
        }
        base = base.saturating_add(stride);
    }
    if !min[0].is_finite() {
        min = apply(template.min);
        max = min;
    }
    FoliagePart {
        template: 0,
        transform,
        min,
        max,
        sway_origin: template.sways.then_some(prop.position),
        prop_fade: None,
        occluder: None,
    }
}

/// One walk over the BAKED parts: the textures to fetch, and the two material
/// counters.
///
/// **One walk and not three.** The population all three are about is the same —
/// the parts that will draw, after the budget — and three separate iterations
/// would be three chances to disagree about it. The prop path derives its
/// counters inside `load_prop_textures` for the same reason.
/// Appends one baked part and grows the foliage's bounds to hold it.
/// `placed` is `(model id, placement index, source geoset)`.
fn add_instance(out: &mut MapFoliage, instance: FoliagePart, placed: (u32, usize, &GeometryPart)) {
    for axis in 0..3 {
        if let (Some(lo), Some(hi)) = (out.min.get_mut(axis), out.max.get_mut(axis)) {
            *lo = lo.min(instance.min.get(axis).copied().unwrap_or(f32::INFINITY));
            *hi = hi.max(instance.max.get(axis).copied().unwrap_or(f32::NEG_INFINITY));
        }
    }
    out.parts.push(instance);
    out.origins
        .push(crate::map_content::geometry::PartOrigin::of(
            placed.0, placed.1, placed.2,
        ));
}

/// The bake's policy and the progress it reports into, as one argument.
#[derive(Clone, Copy)]
struct BakeRun<'a> {
    policy: FoliagePolicy,
    progress: &'a crate::load_progress::LoadProgress,
}

fn part_tally(foliage: &MapFoliage) -> PartTally {
    let mut tally = PartTally::default();
    for part in &foliage.parts {
        let Some(template) = foliage.templates.get(part.template) else {
            continue;
        };
        tally.cut_out = tally
            .cut_out
            .saturating_add(usize::from(template.alpha_test.is_some()));
        tally.op_unread = tally
            .op_unread
            .saturating_add(usize::from(template.op_unread));
    }
    for template in &foliage.templates {
        if let Some(file_id) = template.base_texture
            && !tally.wanted.contains(&file_id)
        {
            tally.wanted.push(file_id);
        }
        for file_id in template.stages.texture_ids() {
            if !tally.wanted.contains(&file_id) {
                tally.wanted.push(file_id);
            }
        }
    }
    tally
}

/// What [`part_tally`] found.
#[derive(Default)]
struct PartTally {
    /// Distinct base-texture ids, in first-baked order.
    wanted: Vec<u32>,
    /// [`FoliageOutcome::parts_cut_out`].
    cut_out: usize,
    /// [`FoliageOutcome::parts_op_unread`].
    op_unread: usize,
}

/// Places one placement's geosets into `out`, each as a part of its
/// (model, mip, geoset) template, made the first time one is placed
/// (`templates`).
fn bake_plant(
    (out, templates): (&mut MapFoliage, &mut BTreeMap<(u32, u32, usize), usize>),
    model: &[GeometryPart],
    (prop, rotation, sways, impostor_class, occluder): (
        &ScatteredProp,
        [[f32; 3]; 3],
        bool,
        u32,
        Option<crate::props::occlusion::FoliageOccluder>,
    ),
    (model_id, index): (u32, usize),
) {
    let prop_fade = prop_fade_band(prop.mip, impostor_class);
    for (geoset, p) in model.iter().enumerate() {
        let at = *templates
            .entry((model_id, prop.mip, geoset))
            .or_insert_with(|| {
                out.templates.push(template_of(p, prop, sways));
                out.templates.len().saturating_sub(1)
            });
        let Some(template) = out.templates.get(at) else {
            continue;
        };
        let part = FoliagePart {
            template: at,
            prop_fade,
            occluder,
            ..place(template, prop, rotation)
        };
        add_instance(out, part, (model_id, index, p));
    }
}

/// What a decoded model's `rig` says beside its parts: whether it carries
/// [`CLUSTER_SWAY_FLAG`], and its model def, from its last `0x0FA1` cylinder
/// records ([`crate::props::occlusion::model_def_top`]) and its geometry flags'
/// `0x40`.
fn model_traits(
    rig: &crate::props::animation::ModelRig,
) -> (bool, crate::props::occlusion::FoliageModelDef) {
    let flags = rig.geometry_flags;
    let records = rig
        .skeleton
        .as_deref()
        .map_or_default(crate::props::occlusion::skeleton_cylinder_records);
    (
        flags.is_some_and(|flags| flags & CLUSTER_SWAY_FLAG != 0),
        crate::props::occlusion::FoliageModelDef::of(records, flags),
    )
}

/// The empty result carrying `reason`.
fn refuse(file_id: u32, reason: &'static str) -> MapFoliage {
    MapFoliage {
        templates: Vec::new(),
        parts: Vec::new(),
        origins: Vec::new(),
        textures: Vec::new(),
        outcome: Some(FoliageOutcome {
            file_id,
            placements: 0,
            placements_drawn: 0,
            models: 0,
            models_refused: 0,
            placements_refused_model: 0,
            placements_emitted: 0,
            name_entries: 0,
            unresolved_names: 0,
            textures_named: 0,
            textures_decoded: 0,
            textures_refused: 0,
            parts_cut_out: 0,
            parts_op_unread: 0,
            baked_bytes: 0,
            budget_spent: false,
            skipped: Some(reason),
        }),
        min: [0.0; 3],
        max: [0.0; 3],
        effects: crate::props::effects::PropEffects::default(),
        lod_sizes: BTreeMap::new(),
    }
}

/// Emits one event per foliage load.
///
/// **One event for the operation, never one per plant**: a map can place
/// thousands of them.
fn report(outcome: FoliageOutcome, parts: usize) {
    tracing::info!(
        file_id = outcome.file_id,
        placements = outcome.placements,
        placements_drawn = outcome.placements_drawn,
        models = outcome.models,
        models_refused = outcome.models_refused,
        placements_refused_model = outcome.placements_refused_model,
        placements_emitted = outcome.placements_emitted,
        name_entries = outcome.name_entries,
        unresolved_names = outcome.unresolved_names,
        textures_named = outcome.textures_named,
        textures_decoded = outcome.textures_decoded,
        textures_refused = outcome.textures_refused,
        parts_cut_out = outcome.parts_cut_out,
        parts_op_unread = outcome.parts_op_unread,
        baked_bytes = outcome.baked_bytes,
        budget_spent = outcome.budget_spent,
        parts,
        "map foliage decoded"
    );
}

#[cfg(test)]
mod tests;
