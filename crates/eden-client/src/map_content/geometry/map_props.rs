//! One map's drawable props ([`MapProps`]): the authored static instances it
//! places on its terrain, as baked parts and what a draw asks of each.

use super::{
    GeometryPart, MeshDesc, PartAlphaTest, PartDrawState, PartGlow, PropsOutcome, SceneTexture,
    Sphere,
};

/// One baked prop instance's geoset: a descriptor and owned world-space bytes.
///
/// **Its own type rather than `crate::geometry::GeometryPart`**, and the reason
/// is a property of this rung rather than a preference. A `GeometryPart`
/// carries a composite atlas slot and a material blend state, neither of which
/// a prop uses today -- see [`load_props`] -- and it is not `Clone`, which a
/// per-instance bake needs by construction. Carrying six fields that are all
/// used beats carrying eight of which two are always ignored.
///
/// The base texture is the sixth field.
#[derive(Debug, Clone)]
pub(super) struct PropPart {
    pub(super) desc: MeshDesc,
    pub(super) vertices: Vec<u8>,
    pub(super) indices: Vec<u8>,
    pub(super) min: [f32; 3],
    pub(super) max: [f32; 3],
    /// The `.dat` file id of the texture this geoset's material names at layer
    /// 0, copied from the model's `GeometryPart::base_texture`.
    ///
    /// **Per PART, not per instance**, and that is the whole of the join: every
    /// instance of one model carries the same id, so [`MapProps::textures`]
    /// decodes it once and the caller binds the same handle to all of them.
    pub(super) base_texture: Option<u32>,
    /// The alpha test this geoset's material asks for, or `None`.
    ///
    /// **Per PART and never per instance**, for the same reason
    /// [`Self::base_texture`] is: the test comes from the MODEL's material, and
    /// placing a copy of that model somewhere else cannot change what its
    /// leaves are shaped like.
    pub(super) alpha_test: PartAlphaTest,
    /// Whether the geoset's material yielded **no `texOps[0]` at all**, as
    /// against an op that asks for no test.
    ///
    /// **Kept because [`Self::alpha_test`] cannot say it.** Both causes land
    /// on `None` there, and only one of them is a gap — see
    /// [`PropsOutcome::parts_op_unread`], whose count this is the input to. It
    /// does not cross the seam: a draw is identical either way.
    pub(super) op_unread: bool,
    /// The material's blend equation, depth-write rule and queue band,
    /// [`MapProps::part_state`]. Per PART, for `alpha_test`'s reason.
    pub(super) state: PartDrawState,
    /// The model material's pass-0 stage program, [`MapProps::part_stages`].
    pub(super) stages: crate::part_stages::MaterialStages,
    /// This INSTANCE's baked lightmap (the `Props` chunk's section 6),
    /// [`MapProps::part_lightmap`]: set only where the part has a plate stage
    /// to sample it (`crate::part_stages::PartStage::plate`).
    pub(super) lightmap: Option<u32>,
    /// `GeometryPart::lods` (then `indices` is the whole stored block), with
    /// a baked instance's origin ([`MapProps::part_lods`]).
    pub(super) lods: Option<PropLods>,
    /// [`MapProps::part_glow`].
    pub(super) glow: Option<PartGlow>,
    /// [`MapProps::part_bound`].
    pub(super) bound: Option<Sphere>,
}

/// [`PropPart::lods`]: the LOD windows and a baked instance's origin.
pub(super) type PropLods = ([(u32, u32); 3], Option<[f32; 3]>);

/// One prop part as [`MapProps::part`] hands it over.
///
/// The first five values are exactly `eden_render::Scene::load`'s geometry
/// arguments, in order. The sixth is the `.dat` file id of the texture the
/// geoset samples at layer 0 — [`crate::SceneTexture::file_id`], and the key
/// into the map the caller builds from [`MapProps::textures`].
///
/// **There is no atlas-slot value here, and its absence is a measurement
/// rather than an omission** — see `load_props`. A named alias and not a bare
/// tuple only because `clippy::type_complexity` refuses the tuple -- the same
/// reason [`crate::scene::geometry::ScenePart`] is one, and it changes nothing
/// for `eden-cli`, which destructures the six values with `let` and never
/// writes this name.
pub type PropPartRef<'a> = (
    MeshDesc,
    &'a [u8],
    &'a [u8],
    [f32; 3],
    [f32; 3],
    Option<u32>,
    PartAlphaTest,
);

/// [`MapProps::part_lods`]: `((descriptor, whole index block), LOD windows,
/// origin, (radius, height))`.
pub type PartLods<'a> = (
    (MeshDesc, &'a [u8]),
    [(u32, u32); 3],
    Option<[f32; 3]>,
    (f32, f32),
);

/// Where one baked part came from, for naming it in a triage capture.
///
/// Not drawn and not a seam value: `eden-cli` prints it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartOrigin {
    /// The model's `.dat` file id.
    pub model_id: u32,
    /// The index into the map's prop instance array (or, for foliage, into the
    /// scattered placement list).
    pub instance: usize,
    /// The geoset's index in the model (`Geoset::index`).
    pub geoset: u32,
    /// The material's `texOps[0]`, or `None` when no op was read.
    pub op: Option<u32>,
}

impl PartOrigin {
    /// The origin of `part`, placed as `instance` of model `model_id`.
    #[must_use]
    pub(crate) const fn of(model_id: u32, instance: usize, part: &GeometryPart) -> Self {
        Self {
            model_id,
            instance,
            geoset: part.geoset,
            op: part.blend.op,
        }
    }
}

/// The bin radius of a prop whose record carries none.
pub const PROP_BIN_DEFAULT_RADIUS: f32 = 200.0;

/// `PropInstance::flags_2e` bit 1: the prop is always drawn, whatever the
/// horizon cull says.
pub const PROP_ALWAYS_FLAG: u8 = 2;

/// `PropInstance::flags_2e` bit 3: the prop is lit by no directional light,
/// only the ambient and the omnis.
pub const PROP_NO_DIRECTIONAL_FLAG: u8 = 8;

/// Where a prop instance is binned: its world xy and the radius
/// of its square, `modelBoundingRadius × scale`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PropBin {
    /// World `(x, y)`.
    pub position: [f32; 2],
    /// The model's kind-0 bounding cylinder radius times the scale: the
    /// record's `+0x2A`;
    /// [`PROP_BIN_DEFAULT_RADIUS`] when it is not a
    /// positive number.
    pub radius: f32,
    /// [`PROP_ALWAYS_FLAG`]: never culled.
    pub always: bool,
    /// [`PROP_NO_DIRECTIONAL_FLAG`]: no sun, no fill.
    pub no_directional: bool,
}

impl PropBin {
    /// The bin of `prop`.
    #[must_use]
    pub fn of(prop: &eden_assets::map::props::PropInstance) -> Self {
        let radius = if prop.unknown_2a.is_finite() && prop.unknown_2a > 0.0 {
            prop.unknown_2a
        } else {
            PROP_BIN_DEFAULT_RADIUS
        };
        Self {
            position: [prop.position[0], prop.position[1]],
            radius,
            always: prop.flags_2e & PROP_ALWAYS_FLAG != 0,
            no_directional: prop.flags_2e & PROP_NO_DIRECTIONAL_FLAG != 0,
        }
    }
}

/// One map's drawable props, as owned bytes.
#[derive(Debug, Default)]
pub struct MapProps {
    pub(super) parts: Vec<PropPart>,
    /// [`Self::part_origin`], index-aligned with `parts` by [`add_instance`].
    pub(super) origins: Vec<PartOrigin>,
    /// Each drawn instance's model file id and [`Self::prop_bin`], by prop
    /// instance index.
    pub(super) bins: Vec<Option<(u32, PropBin)>>,
    pub(super) outcome: Option<PropsOutcome>,
    pub(super) min: [f32; 3],
    pub(super) max: [f32; 3],
    /// Every base texture the drawn parts name, decoded once per distinct
    /// `.dat` file id, in first-named order. Empty is a valid state: it draws
    /// every prop flat, exactly as they drew before this existed.
    pub(super) textures: Vec<SceneTexture>,
    /// The `DDS ` cube maps the parts' `DX9S` techniques name (e.g. the
    /// normalisation cube of bump rocks).
    pub(super) cubes: Vec<crate::agent_model::CubeTexture>,
    /// The instances drawn unbaked and posed per frame; their model-space
    /// template parts are in `parts` (`crate::props::animation`).
    pub(super) animation: crate::props::animation::PropAnimation,
    /// The drawn instances whose model carries clouds or lightning.
    pub(super) effects: crate::props::effects::PropEffects,
    /// [`MapProps::clouds_in_light`].
    pub(super) clouds_in_light: Vec<crate::props::effects::CloudInLight>,
    /// Each decoded model's occluder data
    /// ([`crate::props::occlusion::PropOccluder`]), by model file id.
    pub(super) occluders: std::collections::BTreeMap<u32, crate::props::occlusion::PropOccluder>,
    /// Model id → its bounding cylinder 0's `(radius, top − bottom)`, for the
    /// distance LOD rule ([`MapProps::part_lods`]); only models with LODs.
    pub(super) lod_sizes: std::collections::BTreeMap<u32, (f32, f32)>,
}

impl MapProps {
    /// Model `model_id`'s occluder data (slot-0 cylinder and
    /// the never-fade flag); `None` for a model with no skeleton cylinder.
    #[must_use]
    pub fn occluder(&self, model_id: u32) -> Option<crate::props::occlusion::PropOccluder> {
        self.occluders.get(&model_id).copied()
    }

    /// The drawn instances' particle clouds and lightning.
    #[must_use]
    pub fn effects(&self) -> &crate::props::effects::PropEffects {
        &self.effects
    }

    /// The clouds among [`Self::effects`] that are drawn before the light
    /// they stand in.
    #[must_use]
    pub fn clouds_in_light(&self) -> &[crate::props::effects::CloudInLight] {
        &self.clouds_in_light
    }

    /// The baked parts that only add light. A posed instance's have no place
    /// of their own here.
    pub(super) fn light_parts(&self) -> Vec<crate::props::effects::LightPart> {
        let posed: std::collections::BTreeSet<usize> = (0..self.animation.instance_count())
            .filter_map(|instance| self.animation.instance_parts(instance))
            .flat_map(|(templates, _)| templates)
            .collect();
        let parts = self.parts.iter().zip(&self.origins).enumerate();
        parts
            .filter(|(index, (part, _))| part.state.adds_light() && !posed.contains(index))
            .map(|(index, (part, origin))| crate::props::effects::LightPart {
                prop: origin.instance,
                part: index,
                bounds: (part.min, part.max),
            })
            .collect()
    }

    /// The moving and billboard instances, posed per frame.
    #[must_use]
    pub fn animation(&self) -> &crate::props::animation::PropAnimation {
        &self.animation
    }

    /// How many parts are ready to draw.
    #[must_use]
    pub fn len(&self) -> usize {
        self.parts.len()
    }

    /// Whether nothing decoded. A valid state: a map may author no props, and
    /// a few maps carry no path table at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// What happened, drawn or not.
    #[must_use]
    pub fn outcome(&self) -> Option<PropsOutcome> {
        self.outcome
    }

    /// The union of every drawn part's bounding box, in world space.
    #[must_use]
    pub const fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        (self.min, self.max)
    }

    /// One part, as `eden_render::Scene::load`'s first five arguments plus the
    /// `.dat` file id of the texture it samples and the alpha test its
    /// material asks for.
    ///
    /// The same shape [`crate::scene::geometry::ScenePart`] hands over, minus
    /// the atlas slot and the blend equation: see `load_props` for why a prop
    /// needs no slot, and [`PropsOutcome::parts_textured`] for what the sixth
    /// value resolves to in practice.
    ///
    /// **A `Some(id)` with no entry in the caller's map is the fallback case,
    /// not an error.** The caller draws that part in its own flat colour — it
    /// must never bind an empty atlas for it, which draws opaque black.
    ///
    /// # The seventh value is the cut-out, and dropping it draws a tree as a
    /// # rectangle
    ///
    /// [`PartAlphaTest`], resolved from the geoset's material by
    /// `alpha_test_of`. A caller that ignores it draws every leaf card,
    /// fence and grate as the opaque quad its texture happens to sit on.
    /// [`PropsOutcome::parts_cut_out`] is the population, so a caller that
    /// wires it can check the count rather than the picture.
    ///
    /// **The framebuffer blend equation is deliberately NOT here.** The op
    /// that resolves this test resolves one too, and applying it alone
    /// regresses foliage: a blended card writes depth and occludes the cards
    /// behind it. The cut-out needs no pass ordering to be right.
    #[must_use]
    pub fn part(&self, index: usize) -> Option<PropPartRef<'_>> {
        let part = self.parts.get(index)?;
        // LOD 0 alone, the head of a block kept whole ([`Self::part_lods`]).
        let (desc, indices) = match part.lods {
            Some(([(_, n0), ..], _)) => (
                MeshDesc {
                    index_count: n0,
                    ..part.desc
                },
                part.indices
                    .get(..usize::try_from(n0).ok()?.checked_mul(2)?)?,
            ),
            None => (part.desc, part.indices.as_slice()),
        };
        Some((
            desc,
            &part.vertices,
            indices,
            part.min,
            part.max,
            part.base_texture,
            part.alpha_test,
        ))
    }

    /// Part `index`'s geoset LODs for the distance rule, when its geoset
    /// stores reduced ones or hides far: its whole index block (with its
    /// descriptor), each LOD's `(first index, count)` in it, the model's
    /// origin (`None` for a posed template: each instance's own) and
    /// its bounding cylinder 0's `(radius, height)`.
    #[must_use]
    pub fn part_lods(&self, index: usize) -> Option<PartLods<'_>> {
        let part = self.parts.get(index)?;
        let (windows, origin) = part.lods?;
        let size = self.lod_sizes.get(&self.origins.get(index)?.model_id)?;
        Some(((part.desc, &part.indices), windows, origin, *size))
    }

    /// One part's blend equation, depth-write rule and render-queue band.
    ///
    /// **Beside [`Self::part`] rather than in its tuple**, so a caller that
    /// predates it keeps compiling and keeps drawing every part opaque,
    /// depth-written, in band 2 -- exactly as before. A caller that applies
    /// the blend must apply the depth rule and the band with it: a blended
    /// card that writes depth occludes the cards behind it.
    #[must_use]
    pub fn part_state(&self, index: usize) -> Option<PartDrawState> {
        self.parts.get(index).map(|part| part.state)
    }

    /// The bound a baked part is ordered by where its band is drawn
    /// back to front, in the world; `None` in any other band and for a
    /// template, whose instances carry their own
    /// (`RestBound::posed` by their palette).
    #[must_use]
    pub fn part_bound(&self, index: usize) -> Option<Sphere> {
        self.parts.get(index)?.bound
    }

    /// How one part glows, where a baked one stands and in its model's space
    /// for a template; `None`: it adds nothing to the picture.
    #[must_use]
    pub fn part_glow(&self, index: usize) -> Option<PartGlow> {
        self.parts.get(index)?.glow
    }

    /// One part's pass-0 stage program under the map's mod2x latch
    /// (`crate::part_stages`); `None` past the end.
    #[must_use]
    pub fn part_stages(
        &self,
        index: usize,
        mod2x: bool,
    ) -> Option<Result<&crate::part_stages::PartStages, crate::part_stages::PartStagesRefusal>>
    {
        self.parts.get(index).map(|part| part.stages.get(mod2x))
    }

    /// Part `index`'s pass-0 program with a model effect's
    /// `appended` layers (`MaterialStages::with_appended`, the agents' hover
    /// path, `AgentModel::part_stages_with`); `None` past the end or for a
    /// material that takes none.
    #[must_use]
    pub fn part_stages_with(
        &self,
        index: usize,
        appended: &[crate::part_stages::AppendedLayer],
        mod2x: bool,
    ) -> Option<Result<crate::part_stages::PartStages, crate::part_stages::PartStagesRefusal>> {
        let part = self.parts.get(index)?;
        let band = part.state.band;
        part.stages.with_appended(appended, mod2x).map(|program| {
            program.map(|mut stages| {
                crate::part_stages::drop_skipped_hover_pass(&mut stages, band, appended);
                stages
            })
        })
    }

    /// One part's per-draw wrapped-lambert verdict
    /// (`crate::part_stages::MaterialStages::wrap_lambert`).
    #[must_use]
    pub fn part_wrap_lambert(&self, index: usize) -> bool {
        self.parts
            .get(index)
            .is_some_and(|part| part.stages.wrap_lambert())
    }

    /// One part's picked `DX9S` technique (`crate::dx9s_material`), when its
    /// material has one.
    #[must_use]
    pub fn part_dx9s(&self, index: usize) -> Option<&crate::dx9s_material::Dx9sTechnique> {
        self.parts
            .get(index)
            .and_then(|part| part.stages.dx9s())
            .map(AsRef::as_ref)
    }

    /// One part's instance lightmap: the `.dat` file id the map's `Props`
    /// section 6 names for the instance this part was baked from
    /// (`eden_assets::map::prop_lightmaps`), when its material has a plate
    /// stage to sample it. Its plate stages sample this file instead of the
    /// model's own.
    #[must_use]
    pub fn part_lightmap(&self, index: usize) -> Option<u32> {
        self.parts.get(index).and_then(|part| part.lightmap)
    }

    /// Which model, instance and geoset part `index` was baked from.
    #[must_use]
    pub fn part_origin(&self, index: usize) -> Option<PartOrigin> {
        self.origins.get(index).copied()
    }

    /// The Info window's "Props within range of target"
    /// (`InfoWindow.cpp` 852–879): each drawn prop instance within `range`
    /// of `at` (its bin's xy): its model file id, distance and xy, in
    /// instance order.
    #[must_use]
    pub fn instances_near(&self, at: [f32; 2], range: f32) -> Vec<(u32, f32, [f32; 2])> {
        self.bins
            .iter()
            .flatten()
            .filter_map(|(model_id, bin)| {
                let d = (bin.position[0] - at[0]).hypot(bin.position[1] - at[1]);
                (d <= range).then_some((*model_id, d, bin.position))
            })
            .collect()
    }

    /// Prop instance `instance`'s partition bin, `None` for an instance not
    /// drawn here.
    #[must_use]
    pub fn prop_bin(&self, instance: usize) -> Option<PropBin> {
        let (_, bin) = self.bins.get(instance).copied().flatten()?;
        Some(bin)
    }

    /// Whether part `index`'s instance takes no directional light
    /// ([`PROP_NO_DIRECTIONAL_FLAG`]).
    #[must_use]
    pub fn part_no_directional(&self, index: usize) -> bool {
        self.part_origin(index)
            .and_then(|origin| self.prop_bin(origin.instance))
            .is_some_and(|bin| bin.no_directional)
    }

    /// Every distinct base texture the drawn parts name, decoded to
    /// `R8G8B8A8`, in first-named order.
    ///
    /// The caller uploads each and keys the handles by
    /// [`SceneTexture::file_id`](crate::SceneTexture::file_id), which is the
    /// sixth value [`Self::part`] hands over. **An id a part names and this
    /// list does not carry is a texture that would not decode**, counted as
    /// [`PropsOutcome::textures_refused`]; there is deliberately no
    /// placeholder entry for it, because a placeholder is a bound-but-empty
    /// atlas and that draws opaque black rather than falling back.
    #[must_use]
    pub fn textures(&self) -> &[SceneTexture] {
        &self.textures
    }

    /// The `DDS ` cube maps the parts' `DX9S` techniques name, by file.
    #[must_use]
    pub fn cubes(&self) -> &[crate::agent_model::CubeTexture] {
        &self.cubes
    }
}
