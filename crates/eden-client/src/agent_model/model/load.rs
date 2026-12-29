//! Loading a model: each kind's files, and the textures its parts draw with.

use std::sync::Arc;
use std::time::Instant;

use eden_assets::composite::emblem::GuildTabard;
use eden_assets::composite::{CompositeData, ResolvedModel, WornPiece, resolve_dyed};
use eden_store::AssetSource;

use super::super::AgentModelError;
use super::super::ground_item::{GroundItem, GroundModel, ground_model};
use super::super::load_cache::LoadCache;
use super::super::load_phases::LoadPhases;
use super::assemble::skeleton_of;
use super::{AgentKind, AgentModel, CAPE_COMPOSITE_TYPE, CubeTexture, DEFAULT_TABARD, Lookup};
use crate::geometry::{
    GeometryPart, body_colours_for, build_atlases_with, decode_model_parts, emblem_atlas, fetch,
    load_model_parts_with,
};
use crate::props::animation::ModelRig;
use crate::scene::geometry::SceneTexture;

/// The cape piece: the id lookup `(9, race, profession)[0]`, the race and
/// profession the base components read too. `None` for an empty list (the
/// client shows none).
fn cape_piece(data: &CompositeData, appearance: u32) -> Option<WornPiece> {
    let appearance = eden_assets::composite::Appearance::from_word(appearance).ok()?;
    let ids = data.ids_with_fallback(
        usize::from(appearance.race.index()),
        usize::from(appearance.profession.index()),
        usize::try_from(CAPE_COMPOSITE_TYPE).ok()?,
    );
    let Some(&item_id) = ids.first() else {
        tracing::debug!("composite: the profession has no cape item");
        return None;
    };
    Some(WornPiece { item_id, dye: None })
}

/// Every texture the parts draw with: each base texture, then every texture
/// their stage programs name (any pass, both mod2x variants, the `DX9S`
/// technique), as `map_content::geometry::load_prop_textures` collects a prop's; then
/// the clouds' and lightnings' materials'.
/// Base textures alone left `eden-cli`'s stage mapper refusing every
/// multi-layer agent material ("texture not decoded"), so those parts drew
/// their base texture flat (model 158403's plate stages).
fn load_part_textures<'p>(
    source: &dyn AssetSource,
    parts: impl IntoIterator<Item = &'p GeometryPart>,
    rig: &ModelRig,
    cache: &mut LoadCache,
) -> Vec<SceneTexture> {
    let parts: Vec<&GeometryPart> = parts.into_iter().collect();
    let mut wanted: Vec<u32> = Vec::new();
    let cloud_ids = rig
        .clouds
        .iter()
        .flat_map(|source| &source.looks)
        .chain(rig.lightnings.iter().flat_map(|file| &file.looks))
        .flat_map(|look| look.stages.texture_ids());
    let part_ids = parts.iter().flat_map(|part| {
        part.base_texture
            .into_iter()
            .chain(part.stages.texture_ids())
    });
    for file_id in part_ids.chain(cloud_ids) {
        if !wanted.contains(&file_id) {
            wanted.push(file_id);
        }
    }
    // Each decoded once per session (`load_cache`).
    let (textures, refused) = cache.textures(source, &wanted);
    tracing::debug!(
        textures = textures.len(),
        refused,
        parts = parts.len(),
        "agent textures decoded"
    );
    textures
}

/// Every `DDS ` cube map the parts' `DX9S` techniques name, decoded once per
/// file ([`CubeTexture`]); a layer file that is no six-face `DDS ` cube is
/// left out (the client's cube load fails on it and binds its placeholder).
fn load_part_cubes(source: &dyn AssetSource, parts: &[GeometryPart]) -> Vec<CubeTexture> {
    load_cubes(source, part_cube_ids(parts))
}

/// The cube-map candidates `parts`' techniques sample: every layer's own
/// file, and the player blit-slot-4 cube
/// ([`crate::dx9s_material::ENVIRONMENT_CUBE_FALLBACK`]) when a layer names
/// that slot.
pub(crate) fn part_cube_ids(parts: &[GeometryPart]) -> Vec<u32> {
    let techniques = || parts.iter().filter_map(|part| part.stages.dx9s());
    let env = techniques().any(|t| t.env_cubes.iter().any(|&e| e));
    techniques()
        .flat_map(|technique| technique.textures.iter().flatten().copied())
        .chain(env.then_some(crate::dx9s_material::ENVIRONMENT_CUBE_FALLBACK))
        .collect()
}

/// Every `DDS ` cube map among `ids`, decoded once per file; any other file
/// is left out.
pub(crate) fn load_cubes(
    source: &dyn AssetSource,
    ids: impl IntoIterator<Item = u32>,
) -> Vec<CubeTexture> {
    let mut out: Vec<CubeTexture> = Vec::new();
    let mut seen: Vec<u32> = Vec::new();
    for file_id in ids {
        if seen.contains(&file_id) {
            continue;
        }
        seen.push(file_id);
        let Ok(bytes) = fetch(source, file_id) else {
            continue;
        };
        if let Some((width, height, faces)) =
            eden_assets::material::dx9s::dds::decode_cube_level0(&bytes)
        {
            out.push(CubeTexture {
                file_id,
                width,
                height,
                faces,
            });
        }
    }
    out
}

impl AgentModel {
    /// Decodes `kind` out of `source`.
    ///
    /// # Errors
    ///
    /// [`AgentModelError`] when nothing about the model is usable: the
    /// composite will not resolve, or no part decoded.
    pub fn load(source: &dyn AssetSource, kind: &AgentKind) -> Result<Self, AgentModelError> {
        Self::load_with(source, kind, None, &mut LoadCache::default())
    }

    /// [`Self::load`] of `key`: a player with its cape.
    ///
    /// # Errors
    ///
    /// As [`Self::load`].
    pub fn load_key(
        source: &dyn AssetSource,
        key: &super::super::ModelKey,
    ) -> Result<Self, AgentModelError> {
        Self::load_with(
            source,
            &key.kind,
            key.cape.as_ref(),
            &mut LoadCache::default(),
        )
    }

    /// [`AgentModel::load`] sharing `cache`'s decoded files with every other
    /// model loaded through it (`super::super::load_cache`); a player shows `cape`
    /// ([`super::super::ModelKey`]).
    pub(in crate::agent_model) fn load_with(
        source: &dyn AssetSource,
        kind: &AgentKind,
        cape: Option<&GuildTabard>,
        cache: &mut LoadCache,
    ) -> Result<Self, AgentModelError> {
        match kind {
            AgentKind::Npc { model_file_id } => Self::load_npc(source, *model_file_id, cache),
            AgentKind::CompositeNpc {
                skeleton_file_id,
                parts,
            } => Self::load_composite_npc(source, *skeleton_file_id, parts, cache),
            AgentKind::Player { appearance, worn } => {
                Self::load_player(source, *appearance, worn, cape, cache)
            }
            AgentKind::GroundItem(item) => Self::load_ground_item(source, item, cache),
        }
    }

    /// The item agent's model create: a model file ([`GroundModel::File`]), or a
    /// worn piece alone on its profession's skeleton.
    fn load_ground_item(
        source: &dyn AssetSource,
        item: &GroundItem,
        cache: &mut LoadCache,
    ) -> Result<Self, AgentModelError> {
        let data = if item.flags & super::super::dress::ITEM_FLAG_COMPOSITE == 0 {
            None
        } else {
            Some(cache.composite(source)?)
        };
        match ground_model(item, data.as_deref()) {
            Some(GroundModel::File(file_id)) => Self::load_npc(source, file_id, cache),
            Some(GroundModel::Piece { appearance, piece }) => {
                let data = data.ok_or(AgentModelError::Empty)?;
                let mut model = resolve_dyed(&data, appearance, &[piece], 0)
                    .map_err(|_| AgentModelError::Composite("the ground piece will not resolve"))?;
                // The player model create `(skeleton)` then the piece's geometry
                // and component alone: no body part, no base blit.
                model.parts.retain(|part| part.item_id == piece.item_id);
                model.blit_only.clear();
                Self::load_resolved(
                    source,
                    &data,
                    &model,
                    appearance,
                    None,
                    LoadPhases::default(),
                    cache,
                )
            }
            None => Err(AgentModelError::Composite("no ground model for the item")),
        }
    }

    fn load_npc(
        source: &dyn AssetSource,
        file_id: u32,
        cache: &mut LoadCache,
    ) -> Result<Self, AgentModelError> {
        let mut parts = Vec::new();
        // The geosets the default state hides are decoded too: another
        // sequence's tracks show them, per frame ([`Self::vis_latch`]).
        let mut rig = ModelRig {
            cloth: true,
            keep_lods: true,
            keep_hidden: true,
            ..ModelRig::default()
        };
        load_model_parts_with(source, file_id, None, &mut parts, Some(&mut rig))
            .map_err(|reason| AgentModelError::Model { file_id, reason })?;
        let skeleton = rig.skeleton.take().map(Arc::<[u8]>::from);
        let names = rig.sound_names.take();
        let additional = rig.additional_files.take();
        let textures = (
            load_part_textures(source, &parts, &rig, cache),
            load_part_cubes(source, &parts),
        );
        // An emitter-only model (clouds or lightning, no geoset) is a model
        // the client links and draws: most condition auras are (Bleeding's
        // aura row 23, file 15262, Blind's, Disease's, Poison's, Dazed's).
        // The decode returns no part without an error only for one, so an
        // NPC's model is never refused for having none.
        let model = Self::assemble_parts(
            parts,
            rig,
            skeleton,
            Lookup::Compacted,
            textures,
            Vec::new(),
        );
        Ok(model.with_sound_names(names.as_deref()).with_additional(
            source,
            additional.as_deref(),
            cache,
        ))
    }

    /// A map prop's model as [`AgentModel::load`] loads an NPC, for what a
    /// prop's effects draw (`crate::props::effects`): its clouds, lightning and
    /// cloth pieces. Only those textures are decoded -- the baked map
    /// draws the prop's other parts with their own -- and no cube map: a
    /// prop model decoded here cost 150-330 ms per model, nearly all of it
    /// textures and cubes the effects never sample (map 289616).
    ///
    /// # Errors
    ///
    /// As [`AgentModel::load`].
    pub fn load_prop_effects(
        source: &dyn AssetSource,
        file_id: u32,
    ) -> Result<Self, AgentModelError> {
        let mut parts = Vec::new();
        let mut rig = ModelRig {
            cloth: true,
            keep_lods: true,
            ..ModelRig::default()
        };
        load_model_parts_with(source, file_id, None, &mut parts, Some(&mut rig))
            .map_err(|reason| AgentModelError::Model { file_id, reason })?;
        let skeleton = rig.skeleton.take().map(Arc::<[u8]>::from);
        // The `0x0FA6` table, for its placed sounds.
        let names = rig.sound_names.take();
        let cloth: Vec<&GeometryPart> = rig
            .cloths
            .iter()
            .filter_map(|(at, _)| parts.get(*at))
            .collect();
        let textures = (
            load_part_textures(source, cloth, &rig, &mut LoadCache::default()),
            Vec::new(),
        );
        // An EMITTER-ONLY model -- clouds or lightning and no geoset, the
        // rain and fireflies a map places as props -- is what this load exists
        // for, so its empty part list is not the `Empty` an agent's would be. A
        // model with only an ambient sound is kept for the same reason.
        let ambient = skeleton
            .as_deref()
            .and_then(|bytes| eden_assets::model::Skeleton::parse(bytes).ok())
            .is_some_and(|s| !s.ambient_sounds().is_empty());
        if parts.is_empty() && rig.clouds.is_empty() && rig.lightnings.is_empty() && !ambient {
            return Err(AgentModelError::Empty);
        }
        Ok(Self::assemble_parts(
            parts,
            rig,
            skeleton,
            Lookup::Compacted,
            textures,
            Vec::new(),
        )
        .with_sound_names(names.as_deref()))
    }

    /// Every part file decoded onto `skeleton_file_id`'s skeleton, as a
    /// player's composite is (its groups index the skeleton's transforms
    /// uncompacted).
    fn load_composite_npc(
        source: &dyn AssetSource,
        skeleton_file_id: u32,
        files: &[u32],
        cache: &mut LoadCache,
    ) -> Result<Self, AgentModelError> {
        let (skeleton, names, additional) =
            cache.skeleton(source, (skeleton_file_id, false), skeleton_of);
        let mut parts = Vec::new();
        let mut rig = ModelRig {
            cloth: true,
            skeleton_uv: crate::part_stages::UvAnims::of_skeleton(skeleton.as_deref()),
            composite_skeleton: skeleton.clone(),
            keep_lods: true,
            ..ModelRig::default()
        };
        for &file_id in files {
            if let Err(reason) =
                load_model_parts_with(source, file_id, None, &mut parts, Some(&mut rig))
            {
                tracing::debug!(file_id, reason, "composite NPC part skipped");
            }
        }
        let textures = (
            load_part_textures(source, &parts, &rig, cache),
            load_part_cubes(source, &parts),
        );
        Self::assemble(
            parts,
            rig,
            skeleton,
            Lookup::Uncompacted,
            textures,
            Vec::new(),
        )
        .map(|model| {
            model.with_sound_names(names.as_deref()).with_additional(
                source,
                additional.as_deref(),
                cache,
            )
        })
    }

    fn load_player(
        source: &dyn AssetSource,
        appearance: u32,
        worn: &[WornPiece],
        cape: Option<&GuildTabard>,
        cache: &mut LoadCache,
    ) -> Result<Self, AgentModelError> {
        let mut phases = LoadPhases::default();
        // Parsed once per session (`load_cache`): it was fetched and parsed
        // again for every player.
        let data = LoadPhases::time(&mut phases.composite, || cache.composite(source))?;
        let mut pieces = worn.to_vec();
        if cape.is_some() {
            pieces.extend(cape_piece(&data, appearance).filter(|p| !worn.contains(p)));
        }
        let model = LoadPhases::time(&mut phases.resolve, || {
            resolve_dyed(&data, appearance, &pieces, 0)
        })
        .map_err(|_| AgentModelError::Composite("the appearance will not resolve"))?;
        Self::load_resolved(source, &data, &model, appearance, cape, phases, cache)
    }

    /// A resolved composite's skeleton, parts, textures and atlases; a cape
    /// part draws `cape`'s emblem.
    fn load_resolved(
        source: &dyn AssetSource,
        data: &CompositeData,
        model: &ResolvedModel,
        appearance: u32,
        cape: Option<&GuildTabard>,
        mut phases: LoadPhases,
        cache: &mut LoadCache,
    ) -> Result<Self, AgentModelError> {
        let (skeleton, names, additional) = LoadPhases::time(&mut phases.skeleton, || {
            cache.skeleton(source, (model.skeleton.geometry, true), skeleton_of)
        });
        let mut parts = Vec::new();
        let mut rig = ModelRig {
            cloth: true,
            keep_lods: true,
            ..ModelRig::default()
        };
        LoadPhases::time(&mut phases.geometry, || {
            for part in std::iter::once(&model.skeleton).chain(&model.parts) {
                // A zero is "no geometry for this sex" and never a file id; a
                // part that will not decode is skipped, as `load_character`
                // does. Each file is expanded once per session (`load_cache`).
                if part.geometry != 0 {
                    let decoded = cache
                        .form(source, part.geometry)
                        .map_err(|error| error.reason())
                        .and_then(|form| {
                            decode_model_parts(
                                source,
                                part.geometry,
                                &form,
                                None,
                                &mut parts,
                                Some(&mut rig),
                            )
                        });
                    if let Err(reason) = decoded {
                        tracing::debug!(file_id = part.geometry, reason, "agent part skipped");
                    }
                }
            }
            // The geometry combine's seam weld across the
            // composite's parts (`crate::geometry::seams`).
            let _weld = crate::geometry::seams::weld_seams(&mut parts);
            // And its seam-group pass, which keeps the welded
            // copies together under the pose (the body-part cracks).
            let regroup = crate::geometry::seams::regroup_seams(&mut parts, &mut rig.groups);
            tracing::debug!(?regroup, "agent model: seam groups");
        });
        let textures = (
            LoadPhases::time(&mut phases.textures, || {
                load_part_textures(source, &parts, &rig, cache)
            }),
            LoadPhases::time(&mut phases.cubes, || load_part_cubes(source, &parts)),
        );
        // The appearance's own skin and hair colours, as the pregame's
        // `load_character` composites them (the base components): without
        // them every player's hair drew the undyed plate's colour.
        let body = body_colours_for(appearance);
        let began = Instant::now();
        // Each source image decoded once per session (`load_cache`): the
        // skin, face and hair plates and a shared armour's images were
        // decoded again for every player.
        let mut images =
            |file_id: u32, phases: &mut LoadPhases| cache.image(source, file_id, phases);
        let mut atlases = build_atlases_with(&mut images, data, model, body, &mut phases);
        phases.atlases = began.elapsed();
        // A cape (type 9) draws its tabard's emblem in slot 2 each tabard
        // rendered once.
        if model.parts.iter().any(|part| {
            data.item(u32::from(part.item_id))
                .is_some_and(|item| item.composite_type() == CAPE_COMPOSITE_TYPE)
        }) {
            let tabard = cape.copied().unwrap_or(DEFAULT_TABARD);
            LoadPhases::time(&mut phases.emblem, || {
                atlases.extend(cache.emblem(&tabard, || emblem_atlas(source, &tabard)));
            });
        }
        let assembled = LoadPhases::time(&mut phases.assemble, || {
            Self::assemble(parts, rig, skeleton, Lookup::Uncompacted, textures, atlases)
        })?;
        let mut model = LoadPhases::time(&mut phases.additional, || {
            assembled
                .with_sound_names(names.as_deref())
                .with_additional(source, additional.as_deref(), cache)
        });
        model.phases = phases;
        Ok(model)
    }

    /// Records the loader's own phases: animation resolve and the whole load.
    pub(in crate::agent_model) const fn finish_phases(
        &mut self,
        animations: std::time::Duration,
        total: std::time::Duration,
    ) {
        self.phases.animations = animations;
        self.phases.total = total;
    }
}
