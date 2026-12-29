//! The props walk: each distinct model decoded once, each instance placed
//! within the bake budget, and what happened ([`PropsOutcome`]).

use super::{
    AssetSource, GeometryPart, MapProps, PropBin, PropInstance, PropPart, SceneTexture,
    add_lit_instance, add_template, props_table_and_lightmaps, see_through_textures, unbaked_props,
};

/// How much geometry a map's props may bake, and what happens when that runs
/// out.
///
/// # Why a budget rather than an instance count
///
/// **Every instance is baked into its own vertex block, because nothing in the
/// renderer takes a per-draw model matrix.** `mesh.vert`'s model transform is
/// identity, and `MeshDraw` carries no transform field, so the only place a
/// prop's rotation, scale and position can be applied today is the vertices
/// themselves, exactly as terrain bakes its heights.
///
/// That makes the cost **instances x their models' geometry**, not models'
/// geometry, and the difference matters: a busy map places thousands of
/// instances drawn from a few hundred models. A count cap would spend the
/// whole allowance on eleven large models or on four thousand small ones with
/// no way to tell in advance; a byte budget spends it on whatever is there.
///
/// **A per-draw model matrix is the real fix and it is deliberately not
/// attempted here.** It belongs in `eden-render`'s `mesh.rs` — a `mat4` in the
/// push constant beside `mvp` — which this crate does not own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PropPolicy {
    /// The most vertex plus index bytes to bake, across every instance.
    ///
    /// Instances are taken in **file order** until the next one would exceed
    /// this, and [`PropsOutcome::instances_drawn`] then differs from
    /// [`PropsOutcome::instances`]. File order rather than any notion of
    /// importance: nothing in the chunk ranks props, and inventing a ranking
    /// would make the picture depend on a rule the file does not have.
    pub max_baked_bytes: usize,
    /// Pose moving and billboard props per frame instead of baking them
    /// (`crate::props::animation`). `false` bakes every instance.
    pub animate: bool,
}

impl Default for PropPolicy {
    /// 256 MiB, roughly twice what the largest retail map bakes, which makes it
    /// a **guard against a hostile file** rather than a throttle on a real one:
    /// a `u16` instance count against a large model is the shape that would
    /// otherwise allocate without bound.
    ///
    /// `the_retail_prop_bake_fits_the_default_budget` goes red if a patch ever
    /// ships a map the constant no longer covers.
    fn default() -> Self {
        Self {
            max_baked_bytes: 256 * 1024 * 1024,
            animate: true,
        }
    }
}

/// What happened to one map's props.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PropsOutcome {
    /// The map file id.
    pub file_id: u32,
    /// Authored instances the chunk holds.
    pub instances: usize,
    /// Instances whose geometry was baked and will draw.
    ///
    /// Less than [`Self::instances`] when the budget ran out or when a model
    /// would not decode; [`Self::budget_spent`] and [`Self::models_refused`]
    /// say which.
    pub instances_drawn: usize,
    /// Distinct model file ids the drawn instances name.
    pub models: usize,
    /// Distinct model file ids that would not fetch or decode.
    pub models_refused: usize,
    /// Instances whose model is one of [`Self::models_refused`].
    ///
    /// Carried so the four instance counters **close**: `instances_drawn +
    /// unresolved_indices + instances_refused_model` accounts for every
    /// instance unless [`Self::budget_spent`]. A bucket that does not close is
    /// how a silently dropped instance looks like a map that simply has fewer
    /// props.
    pub instances_refused_model: usize,
    /// Path table entries.
    pub table_entries: usize,
    /// Instances whose `filename_index` was outside the table, or whose table
    /// entry was not an encoded id.
    ///
    /// **Range-checked here because nothing upstream does it.** The index is
    /// attacker-controlled;
    /// `PropsChunk::check_filename_indices` exists as the seam and this is the
    /// caller that owns the table.
    pub unresolved_indices: usize,
    /// Instances whose orientation basis was not orthonormal to `1e-3`.
    ///
    /// **Counted, never refused.** Retail data is orthonormal, but the format
    /// does not require it. A degenerate basis still draws — flattened, which
    /// is what the file asked for.
    pub skew_bases: usize,
    /// Distinct `.dat` texture ids the drawn parts name at material layer 0.
    ///
    /// Zero is a valid state and means every prop draws flat.
    pub textures_named: usize,
    /// Of [`Self::textures_named`], how many decoded to `R8G8B8A8`.
    pub textures_decoded: usize,
    /// Of [`Self::textures_named`], how many did not resolve to a decodable
    /// ATEX. `textures_decoded + textures_refused == textures_named`.
    pub textures_refused: usize,
    /// Parts that will draw with their own texture.
    ///
    /// A part counts here when it names an id **and** that id decoded. Every
    /// other part falls back to the caller's flat colour, so
    /// `parts - parts_textured` is the fallback count — and the two must be
    /// reported together, because a picture with more colours in it than
    /// before cannot distinguish "textured" from "textured wrongly".
    pub parts_textured: usize,
    /// Parts whose material asks for an alpha test — the CUT-OUTS.
    ///
    /// Reported for the reason [`Self::parts_textured`] is: *"foliage cuts
    /// out now"* is not checkable from a picture, and a zero here on an
    /// outdoor map says the material op never reached the bake.
    ///
    /// Zero is a **valid** state and covers two very different causes — a map
    /// whose props are all opaque, and a map whose prop materials are all in
    /// the binary dialect. [`Self::parts_op_unread`] is what separates them.
    pub parts_cut_out: usize,
    /// Parts whose material yielded **no `texOps[0]` at all** — the half of
    /// `parts - parts_cut_out` that is *"we did not look"* rather than *"the
    /// client says opaque"*.
    ///
    /// # This counter exists because a zero in [`Self::parts_cut_out`] is two
    /// # different findings
    ///
    /// A map whose props are genuinely opaque and a map whose prop materials
    /// are in the **binary (AMAT) dialect** produce the same zero, and only
    /// the second one is a gap. The binary dialect carries no per-layer
    /// `texOps` array — the bytes are not there — so
    /// `eden_assets::material` yields no op and Eden refuses to invent one.
    /// Those parts are not opaque by the material's decision: nothing was read
    /// about them, and they still draw uncut.
    /// Counted over the **baked** parts, like every other per-part counter
    /// here, so a model the budget decoded but no instance reached is not in
    /// it.
    pub parts_op_unread: usize,
    /// Vertex plus index bytes baked.
    pub baked_bytes: usize,
    /// Whether the budget stopped the walk.
    pub budget_spent: bool,
    /// Why nothing was loaded, or `None`.
    pub skipped: Option<&'static str>,
}

pub(super) fn refuse_props(file_id: u32, reason: &'static str) -> MapProps {
    MapProps {
        outcome: Some(PropsOutcome {
            file_id,
            skipped: Some(reason),
            ..PropsOutcome::default()
        }),
        ..MapProps::default()
    }
}

/// Fetches one map's authored props and bakes each instance into world space.
///
/// **Total**, exactly as `load_map` is: every failure is a reason in
/// [`PropsOutcome::skipped`] or a counter, and nothing panics.
///
/// # What this draws, and what it does not
///
/// Each part carries the `.dat` id of
/// the texture its material names at layer 0, and [`MapProps::textures`]
/// decodes each distinct one. A part whose id will not decode keeps no entry
/// and the caller draws it in its flat colour, which is the only fallback that
/// is visible rather than black.
///
/// ## Why a prop needs no composite atlas slot
///
/// `GeometryPart::atlas_slot` is decoded for every model and is deliberately
/// **not** carried here. A layer that names a blit slot (below 6) still samples
/// the model's own texture at `texIdx` — the file id
/// `GeometryPart::base_texture` already carries — **unless the instance filled
/// that slot**. A prop's slots are **3** its baked lightmap, **4** an
/// environment cube map and **5** a post-process surface. Eden fills slot 3
/// alone, and only where the stage program samples it: a part whose material
/// has a plate stage (`crate::part_stages::PartStage::plate`) takes its
/// instance's lightmap ([`MapProps::part_lightmap`], the `Props` chunk's
/// section 6) in that slot. Every other blit slot is empty, so its layer takes
/// the model's texture. **A prop's base texture is therefore right for every
/// slot but a plate's**, which is why there is no slot value to carry and no
/// `part_texture`-style precedence to apply.
///
/// The character compositor never enters this path.
///
/// **Layer 0 only**, as `crate::scene::geometry` is, and for its reason: a
/// later layer is a detail overlay, and an overlay drawn as a base image is
/// wrong texels rather than missing detail. The later layers, slot 3's baked
/// lightmap among them, are the stage program's ([`MapProps::part_stages`]).
///
/// **Foliage is not here and is not missing.** Foliage is `baseId 3`,
/// procedural, generated at load from zone polygons and a seeded RNG, with
/// **no instance list in the file at all**. It is a
/// different system, not a subset of this one.
///
/// # The container is fetched again
///
/// `load_map` already read it. Re-reading costs one archive read — ~30 ms on
/// the retail path against a decode of a few hundred models — and keeps the
/// two loads independently callable and independently testable, which is worth
/// more than the read. A caller drawing both pays it once per map, not per
/// frame.
/// The empty result carrying `reason`.
///
/// Every counter is zero and `min`/`max` are the origin rather than the
/// sentinel infinities, so a caller that reads the bounds of a refused load
/// gets a degenerate box and not a `NaN` camera.
pub fn load_props(source: &dyn AssetSource, file_id: u32, policy: PropPolicy) -> MapProps {
    load_props_with(
        source,
        file_id,
        policy,
        &crate::load_progress::LoadProgress::new(),
    )
}

/// [`load_props`], reporting instances and textures into `progress`.
///
/// A cancelled `progress` stops the instance walk early; the partial result is
/// for a caller that has already decided to drop it.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "one pass over the props chunk, in order"
)]
pub fn load_props_with(
    source: &dyn AssetSource,
    file_id: u32,
    policy: PropPolicy,
    progress: &crate::load_progress::LoadProgress,
) -> MapProps {
    use crate::load_progress::LoadStage;
    let (props, table, lightmaps, tags) = match props_table_and_lightmaps(source, file_id) {
        Ok(read) => read,
        Err(reason) => return refuse_props(file_id, reason),
    };
    // A tagged prop's model is posed, never baked: the server may set its
    // sequence (`270`, the props animation set), even one sequence 0 holds still.
    let tagged_models: std::collections::BTreeSet<u32> = tags
        .iter()
        .filter_map(|&(_, index)| props.props.get(index))
        .filter_map(|prop| {
            table
                .get(usize::from(prop.filename_index))
                .copied()
                .flatten()
        })
        .collect();

    let mut out = unbaked_props();
    let mut models = std::collections::BTreeSet::new();
    let mut refused_models = std::collections::BTreeSet::new();
    let mut cache: std::collections::BTreeMap<u32, Vec<GeometryPart>> =
        std::collections::BTreeMap::new();
    let mut unresolved = 0_usize;
    let mut refused_instances = 0_usize;
    let mut skew = 0_usize;
    let mut baked = 0_usize;
    let mut drawn = 0_usize;
    let mut budget_spent = false;
    let mut effect_models = std::collections::BTreeSet::new();
    let mut placed_effects = Vec::new();

    progress.begin(LoadStage::Props, props.props.len());
    // Every distinct model the walk below can reach, decoded side by side
    // first (one model at a time was most of the props phase).
    // Only the decode moves: the walk still registers, bakes and places in
    // instance order, taking each model's result out of this map, and
    // decodes any it lacks itself.
    let mut predecoded = {
        let mut distinct = std::collections::BTreeSet::new();
        let ids: Vec<u32> = props
            .props
            .iter()
            .filter_map(|prop| {
                table
                    .get(usize::from(prop.filename_index))
                    .copied()
                    .flatten()
            })
            .filter(|&model_id| distinct.insert(model_id))
            .collect();
        let decoded = decode_models(&ids, |model_id| {
            (!progress.is_cancelled()).then(|| decode_one(source, model_id))
        });
        ids.into_iter()
            .zip(decoded)
            .filter_map(|(model_id, decoded)| Some((model_id, decoded?)))
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    for (index, prop) in props.props.iter().enumerate() {
        progress.advance_to(LoadStage::Props, index);
        if progress.is_cancelled() {
            break;
        }
        let Some(Some(model_id)) = table.get(usize::from(prop.filename_index)).copied() else {
            unresolved = unresolved.saturating_add(1);
            continue;
        };
        if !prop.is_orthonormal(1e-3) {
            skew = skew.saturating_add(1);
        }
        if refused_models.contains(&model_id) {
            refused_instances = refused_instances.saturating_add(1);
            continue;
        }

        // Decoded once per distinct model and cloned per instance. The decode
        // is the expensive half -- a container fetch, a `0x0BB8 -> 0x0FA0`
        // expansion and a geoset walk -- and the copy is a memcpy, so a map
        // placing thousands of instances from a few hundred models pays a few
        // hundred decodes.
        let template = match cache.entry(model_id) {
            std::collections::btree_map::Entry::Occupied(held) => held.into_mut(),
            std::collections::btree_map::Entry::Vacant(slot) => {
                let (rig, mut parts) = predecoded
                    .remove(&model_id)
                    .unwrap_or_else(|| decode_one(source, model_id));
                let tagged = tagged_models.contains(&model_id);
                let decoded = decode(&mut out, rig, (policy, tagged), model_id, index, &mut parts);
                let (effects, hidden) = match decoded {
                    Ok(decoded) => decoded,
                    Err(reason) => {
                        tracing::warn!(file_id, model_id, reason, "prop model skipped");
                        refused_models.insert(model_id);
                        refused_instances = refused_instances.saturating_add(1);
                        continue;
                    }
                };
                if effects {
                    effect_models.insert(model_id);
                }
                // A baked instance never draws a geoset the
                // default state hides (only a posed one's tracks show it).
                parts.retain(|part| !hidden.contains(&part.geoset));
                models.insert(model_id);
                slot.insert(parts)
            }
        };

        let cost = instance_cost(&out, model_id, template);
        if baked.saturating_add(cost) > policy.max_baked_bytes {
            budget_spent = true;
            break;
        }
        baked = baked.saturating_add(cost);
        drawn = drawn.saturating_add(1);
        place_effect(&mut placed_effects, &effect_models, (model_id, index, prop));
        if out.bins.len() <= index {
            out.bins.resize(index.saturating_add(1), None);
        }
        if let Some(bin) = out.bins.get_mut(index) {
            *bin = Some((model_id, PropBin::of(prop)));
        }

        // A posed model's instance is placed unbaked.
        if !place(&mut out, model_id, index, prop) {
            add_lit_instance(&mut out, template, prop, (model_id, index), &lightmaps);
        }
    }

    if out.parts.is_empty() {
        out.min = [0.0; 3];
        out.max = [0.0; 3];
    }
    out.animation.set_tags(&tags);
    out.effects = crate::props::effects::PropEffects::load(
        source,
        &placed_effects,
        crate::map_content::wind::MapWind::load(source, file_id),
    );
    // The server's `270`s reach the effects too.
    out.effects.set_tags(&tags);
    out.clouds_in_light = out.effects.clouds_in_light(&out.light_parts());

    // After the bake and over the BAKED parts, not over the model cache: the
    // budget can stop the walk with models decoded that no instance reached,
    // and fetching their textures would spend archive reads on parts that will
    // not draw.
    progress.advance_to(LoadStage::Props, props.props.len());
    let tally = load_prop_textures(source, &out.parts, progress);
    let (textures_refused, parts_textured) = (tally.refused, tally.parts_textured);
    let textures_named = tally.textures.len().saturating_add(textures_refused);
    out.textures = tally.textures;
    let over = |part: &&PropPart| part.state.blends_over_with_depth();
    let see_through = see_through_textures(
        &out.textures,
        out.parts.iter().filter(over).filter_map(|p| p.base_texture),
    );
    for part in &mut out.parts {
        part.state.see_through = part.state.blends_over_with_depth()
            && part
                .base_texture
                .is_some_and(|id| see_through.contains(&id));
    }
    out.cubes = crate::agent_model::model::load_cubes(
        source,
        out.parts
            .iter()
            .filter_map(|part| part.stages.dx9s())
            .flat_map(|technique| technique.textures.iter().flatten().copied()),
    );

    let outcome = PropsOutcome {
        file_id,
        instances: props.props.len(),
        instances_drawn: drawn,
        models: models.len(),
        models_refused: refused_models.len(),
        table_entries: table.len(),
        unresolved_indices: unresolved,
        instances_refused_model: refused_instances,
        skew_bases: skew,
        textures_named,
        textures_decoded: out.textures.len(),
        textures_refused,
        parts_textured,
        parts_cut_out: tally.cut_out,
        parts_op_unread: tally.op_unread,
        baked_bytes: baked,
        budget_spent,
        skipped: None,
    };
    report_props(outcome, out.parts.len());
    out.outcome = Some(outcome);
    out
}

/// One prop model decoded: its rig (or why it will not decode) and the parts
/// it filled. The order-free half of [`decode`], which may run on any thread.
pub(super) type DecodedModel = (
    Result<crate::props::animation::ModelRig, &'static str>,
    Vec<GeometryPart>,
);

/// Decodes `model_id` ([`crate::props::animation::decode_model`]), with
/// its geosets' LODs.
pub(super) fn decode_one(source: &dyn AssetSource, model_id: u32) -> DecodedModel {
    let mut parts = Vec::new();
    let rig = crate::props::animation::decode_model(source, model_id, &mut parts, true);
    (rig, parts)
}

/// `decode(id)` for each of `ids` (any numbers), on up to one thread per core, **answered
/// in `ids`' order** whatever order the decodes finish in: each thread takes
/// one contiguous run and the runs are joined in spawn order, as
/// `map_content::foliage::scatter_cells` does.
pub(crate) fn decode_models<T: Send>(ids: &[u32], decode: impl Fn(u32) -> T + Sync) -> Vec<T> {
    let threads = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let per_thread = ids.len().div_ceil(threads).max(1);
    let decode = &decode;
    std::thread::scope(|scope| {
        let workers: Vec<_> = ids
            .chunks(per_thread)
            .map(|run| scope.spawn(move || run.iter().map(|&id| decode(id)).collect::<Vec<_>>()))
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

/// Registers one decoded prop model (`rig`, with its `parts`); a model that
/// moves or faces the camera, or one a tagged prop places (`tagged`), is
/// registered and its templates appended (`crate::props::animation`). A still
/// model, or `policy.animate` off, bakes. `true`: the model carries particle
/// clouds, lightning or cloth (`crate::props::effects`). With it, the geosets
/// the default state hides (decoded for the posed path only).
fn decode(
    out: &mut MapProps,
    rig: Result<crate::props::animation::ModelRig, &'static str>,
    (policy, tagged): (PropPolicy, bool),
    model_id: u32,
    index: usize,
    parts: &mut [GeometryPart],
) -> Result<(bool, std::collections::BTreeSet<u32>), &'static str> {
    let rig = rig?;
    let hidden = rig.default_hidden.clone();
    // Bounding cylinder 0 and the model's geometry class flags.
    let cylinder = rig
        .skeleton
        .as_deref()
        .and_then(|skeleton| eden_assets::model::collision::bounding_cylinders(skeleton).ok())
        .map(|[slot0, ..]| slot0);
    if parts.iter().any(|part| part.lods.is_some()) {
        let c = cylinder.unwrap_or(eden_assets::model::collision::DEFAULT_CYLINDER);
        out.lod_sizes.insert(model_id, (c.radius, c.top - c.bottom));
    }
    if let Some(cylinder) = cylinder {
        out.occluders.insert(
            model_id,
            crate::props::occlusion::PropOccluder::of(cylinder, rig.geometry_flags),
        );
    }
    // A model whose sequences place sounds, or that has an ambient sound, is
    // kept too (`crate::props::effects` plays them).
    let sounds = rig
        .skeleton
        .as_deref()
        .and_then(|bytes| eden_assets::model::Skeleton::parse(bytes).ok())
        .is_some_and(|skeleton| {
            !skeleton.ambient_sounds().is_empty()
                || (0..skeleton.sequence_count()).any(|sequence| {
                    !skeleton
                        .placed_sounds(sequence, i32::MIN, i32::MAX)
                        .is_empty()
                })
        });
    let effects = !rig.clouds.is_empty() || !rig.lightnings.is_empty() || rig.has_cloth || sounds;
    let first = out.parts.len();
    if !policy.animate {
        return Ok((effects, hidden));
    }
    if out
        .animation
        .add_model(model_id, parts, rig, (first, tagged))
        .is_some()
    {
        for part in parts.iter() {
            add_template(out, part, (model_id, index, part));
        }
    }
    Ok((effects, hidden))
}

/// Keeps instance `index` of `model_id` for `crate::props::effects` when its
/// model is one of `effect_models`.
fn place_effect(
    placed: &mut Vec<crate::props::effects::PlacedEffect>,
    effect_models: &std::collections::BTreeSet<u32>,
    (model_id, index, prop): (u32, usize, &PropInstance),
) {
    if effect_models.contains(&model_id) {
        placed.push(crate::props::effects::PlacedEffect {
            model_id,
            prop_index: index,
            root: crate::props::animation::instance_root(prop),
            keep: None,
            chunk: None,
        });
    }
}

/// Places instance `index` unbaked when its model is posed per frame.
fn place(out: &mut MapProps, model_id: u32, index: usize, prop: &PropInstance) -> bool {
    let bounds = (&mut out.min, &mut out.max);
    out.animation.place(model_id, index, prop, bounds)
}

/// The bytes one instance of `model_id` adds to the props' bake budget:
/// none for a posed model, whose instances [`place`] keeps unbaked (they
/// draw from the one shared template).
pub(super) fn instance_cost(out: &MapProps, model_id: u32, template: &[GeometryPart]) -> usize {
    if out.animation.poses(model_id) {
        0
    } else {
        template_cost(template)
    }
}

/// Vertex plus index bytes one instance of `template` bakes.
pub(super) fn template_cost(template: &[GeometryPart]) -> usize {
    template
        .iter()
        .map(|part| part.vertices.len().saturating_add(part.indices.len()))
        .fold(0, usize::saturating_add)
}

pub(super) fn load_prop_textures(
    source: &dyn AssetSource,
    parts: &[PropPart],
    progress: &crate::load_progress::LoadProgress,
) -> PropTextures {
    let mut wanted: Vec<u32> = Vec::new();
    // The two material counters ride this walk rather than adding their own:
    // it already visits every BAKED part exactly once, which is the population
    // both of them are about.
    let mut cut_out = 0_usize;
    let mut op_unread = 0_usize;
    for part in parts {
        cut_out = cut_out.saturating_add(usize::from(part.alpha_test.is_some()));
        op_unread = op_unread.saturating_add(usize::from(part.op_unread));
        if let Some(file_id) = part.base_texture
            && !wanted.contains(&file_id)
        {
            wanted.push(file_id);
        }
        // The stage program's other layers, and the
        // instance's own lightmap for its plate stages.
        for file_id in part.stages.texture_ids().chain(part.lightmap) {
            if !wanted.contains(&file_id) {
                wanted.push(file_id);
            }
        }
    }
    let (textures, refused) = crate::load_progress::decode_textures_reporting(
        source,
        &wanted,
        crate::load_progress::LoadStage::PropTextures,
        progress,
    );
    // A part counts as textured only when its id is in the DECODED list, not
    // merely when it named one -- the caller's map has no entry for a refused
    // id, so such a part falls back to the flat colour and must be counted on
    // that side of the line.
    let parts_textured = parts
        .iter()
        .filter(|part| {
            part.base_texture
                .is_some_and(|id| textures.iter().any(|texture| texture.file_id() == id))
        })
        .count();
    PropTextures {
        textures,
        refused,
        parts_textured,
        cut_out,
        op_unread,
    }
}

/// What [`load_prop_textures`] found: the decoded textures and the two counts
/// derived from the same walk.
pub(super) struct PropTextures {
    pub(super) textures: Vec<SceneTexture>,
    pub(super) refused: usize,
    pub(super) parts_textured: usize,
    /// Parts whose material asks for an alpha test.
    /// [`PropsOutcome::parts_cut_out`].
    pub(super) cut_out: usize,
    /// Parts whose material yielded no op at all.
    /// [`PropsOutcome::parts_op_unread`].
    pub(super) op_unread: usize,
}

/// Emits one event per prop load.
///
/// **One event for the operation, never one per instance**: a map places
/// thousands of props. Every counter that decides whether the picture is
/// complete is in it, so a reader does not have to run it twice to find out
/// what was left out.
fn report_props(outcome: PropsOutcome, parts: usize) {
    tracing::info!(
        file_id = outcome.file_id,
        instances = outcome.instances,
        instances_drawn = outcome.instances_drawn,
        models = outcome.models,
        models_refused = outcome.models_refused,
        instances_refused_model = outcome.instances_refused_model,
        table_entries = outcome.table_entries,
        unresolved_indices = outcome.unresolved_indices,
        skew_bases = outcome.skew_bases,
        textures_named = outcome.textures_named,
        textures_decoded = outcome.textures_decoded,
        textures_refused = outcome.textures_refused,
        parts_textured = outcome.parts_textured,
        parts_cut_out = outcome.parts_cut_out,
        parts_op_unread = outcome.parts_op_unread,
        baked_bytes = outcome.baked_bytes,
        budget_spent = outcome.budget_spent,
        parts,
        "map props decoded"
    );
}
