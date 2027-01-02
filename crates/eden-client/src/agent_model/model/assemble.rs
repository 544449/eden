//! Building a model out of decoded parts, their rig and its chunks.

use std::sync::Arc;

use eden_assets::animation::cloud_scale::read_cloud_scale_anims;
use eden_assets::animation::constant_anim::read_constant_tracks;
use eden_assets::animation::vis::{VisObjectKind, VisObjectLists, VisTracks};
use eden_assets::map::MapChunks;
use eden_assets::model::cloth_record::ClothRecord;
use eden_assets::model::collision::{DEFAULT_CYLINDER, bounding_cylinders};
use eden_assets::model::{SKELETON_CHUNK_ID, SkeletonData};
use eden_store::AssetSource;

use super::super::AgentModelError;
use super::super::clouds::ModelCloud;
use super::super::lightning::ModelLightning;
use super::super::load_cache::{LoadCache, SkeletonChunks};
use super::super::load_phases::LoadPhases;
use super::super::sequences::AnimationSet;
use super::{AgentModel, CubeTexture, Lookup};
use crate::geometry::{CharacterAtlas, GeometryPart, RuntimeForm};
use crate::map_content::geometry::draw_state_of;
use crate::props::animation::{FileVis, ModelRig};
use crate::scene::geometry::SceneTexture;

/// Whether a figure is see-through as a whole (a ghost, a spirit, a beam of
/// light): a part that blends over what is behind it and writes depth has a
/// texture that is ([`SceneTexture::see_through`]). One answer for the whole
/// model, whose parts the client sorts among themselves. A part drawn from a
/// composite atlas (a player's hair, face and armour) is a cut-out.
fn see_through(
    parts: &[GeometryPart],
    textures: &[SceneTexture],
    atlases: &[CharacterAtlas],
) -> bool {
    let composited = |part: &GeometryPart| {
        part.atlas_slot
            .is_some_and(|slot| atlases.iter().any(|atlas| atlas.slot() == slot))
    };
    let asked = parts
        .iter()
        .filter(|part| draw_state_of(part.blend).blends_over_with_depth() && !composited(part))
        .filter_map(|part| part.base_texture);
    !crate::map_content::geometry::see_through_textures(textures, asked).is_empty()
}

/// The `0x0FA1`, `0x0FA6` and `0x0FA8` chunks of `file_id`'s runtime form
/// `form` (`None`: it would not fetch or expand), or `None` with the reason
/// at `debug`: a composite's skeleton file need not carry geometry, so
/// `load_model_parts_with` refuses it before it would keep the chunk.
pub(in crate::agent_model) fn skeleton_of(
    file_id: u32,
    form: Option<&RuntimeForm>,
) -> SkeletonChunks {
    let Some(form) = form else {
        return (None, None, None);
    };
    let Ok(chunks) = MapChunks::parse(form) else {
        return (None, None, None);
    };
    let raw = |c: &eden_assets::map::RawChunk<'_>| {
        let id = c.id;
        id.base.id() | (u32::from(id.variant) << 24) | (u32::from(id.stage) << 28)
    };
    let chunk = chunks.iter().find(|c| raw(c) == SKELETON_CHUNK_ID);
    if chunk.is_none() {
        tracing::debug!(file_id, "agent skeleton file carries no 0x0FA1 chunk");
    }
    // The same file's `0x0FA6` (the skeleton load reads both).
    let names = chunks
        .iter()
        .find(|c| raw(c) == crate::geometry::SOUND_TABLE_CHUNK_ID)
        .map(|c| Arc::from(c.bytes));
    // And its `0x0FA8` (the additional animation files).
    let additional = chunks
        .iter()
        .find(|c| raw(c) == crate::geometry::ADDITIONAL_FILES_CHUNK_ID)
        .map(|c| Arc::from(c.bytes));
    (chunk.map(|c| Arc::from(c.bytes)), names, additional)
}

/// The most `0x0FA8` names read (`MAX_ADDITIONAL`, the merge's bound).
const MAX_ADDITIONAL_FILES: usize = eden_assets::animation::merge::MAX_ADDITIONAL;

/// A `0x0FA8` payload's names as file ids (`u32 count`, then each name's
/// NUL-terminated UTF-16 units; the path-to-id conversion): `None` for a name
/// that is not a file id. The names before one that runs off the payload are
/// kept; the count is bounded by [`MAX_ADDITIONAL_FILES`].
fn additional_file_ids(payload: &[u8]) -> Vec<Option<u32>> {
    let mut cur = eden_core::Cursor::new(payload);
    let Ok(count) = cur.u32_le() else {
        return Vec::new();
    };
    let count = usize::try_from(count)
        .unwrap_or(usize::MAX)
        .min(MAX_ADDITIONAL_FILES);
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let mut units = Vec::new();
        loop {
            match cur.u16_le() {
                Ok(0) => break,
                Ok(unit) => units.push(unit),
                Err(_) => return out,
            }
        }
        out.push(eden_assets::animation::merge::file_id_from_name(&units));
    }
    out
}

/// [`AgentModel::vis_hiders`]: per part, bit `i` for track `i` (of
/// `tracks`) whose object list names it, a submodel by its geoset and a cloth
/// by its piece's part. Each file's lists name its own parts alone. Tracks
/// from 32 on never hide (the latch's bits end there). Empty when no bit is
/// set.
fn vis_hiders(
    parts: &[GeometryPart],
    cloths: &[(usize, ClothRecord)],
    files: &[FileVis],
    tracks: usize,
) -> Box<[u32]> {
    let mut hiders = vec![0_u32; parts.len()];
    let named = files.iter().enumerate().flat_map(|(at, file)| {
        let end = files
            .get(at.saturating_add(1))
            .map_or((parts.len(), cloths.len()), |next| next.first);
        let lists = file.lists.lists.iter().take(tracks.min(32));
        lists.enumerate().map(move |list| (file.first, end, list))
    });
    for (first, end, (track, list)) in named {
        let bit = u32::try_from(track)
            .ok()
            .and_then(|t| 1_u32.checked_shl(t))
            .unwrap_or(0);
        for object in list {
            match object.kind() {
                VisObjectKind::Submodel => {
                    let own = hiders.iter_mut().zip(parts).take(end.0).skip(first.0);
                    for (mask, part) in own {
                        if part.geoset == object.index {
                            *mask |= bit;
                        }
                    }
                }
                VisObjectKind::Cloth => {
                    let part = usize::try_from(object.index)
                        .ok()
                        .and_then(|cloth| cloths.get(first.1..end.1)?.get(cloth))
                        .map(|&(part, _)| part);
                    if let Some(mask) = part.and_then(|part| hiders.get_mut(part)) {
                        *mask |= bit;
                    }
                }
                _ => {}
            }
        }
    }
    if hiders.iter().all(|&mask| mask == 0) {
        Box::default()
    } else {
        hiders.into()
    }
}

impl AgentModel {
    pub(super) fn assemble(
        parts: Vec<GeometryPart>,
        rig: ModelRig,
        skeleton: Option<Arc<[u8]>>,
        lookup: Lookup,
        textures: (Vec<SceneTexture>, Vec<CubeTexture>),
        atlases: Vec<CharacterAtlas>,
    ) -> Result<Self, AgentModelError> {
        if parts.is_empty() {
            return Err(AgentModelError::Empty);
        }
        Ok(Self::assemble_parts(
            parts, rig, skeleton, lookup, textures, atlases,
        ))
    }

    /// [`AgentModel::assemble`] without its empty-parts refusal (an
    /// emitter-only prop, [`AgentModel::load_prop_effects`]).
    pub(super) fn assemble_parts(
        parts: Vec<GeometryPart>,
        rig: ModelRig,
        skeleton: Option<Arc<[u8]>>,
        lookup: Lookup,
        (textures, cubes): (Vec<SceneTexture>, Vec<CubeTexture>),
        atlases: Vec<CharacterAtlas>,
    ) -> Self {
        // No `0x0FA1` at all: the client's no-record default, Eden's choice.
        let cylinders = skeleton
            .as_deref()
            .and_then(|bytes| bounding_cylinders(bytes).ok())
            .unwrap_or([DEFAULT_CYLINDER; 3]);
        let constant_tracks = skeleton
            .as_deref()
            .and_then(read_constant_tracks)
            .unwrap_or_default();
        let scale_anims = skeleton
            .as_deref()
            .and_then(read_cloud_scale_anims)
            .unwrap_or_default();
        let colours = &constant_tracks.colours;
        let (geometry_flags, dye_mask) = (rig.geometry_flags.unwrap_or(0), rig.dye_mask);
        let clouds = ModelCloud::build_all(&rig.clouds, colours, &scale_anims);
        let mut cloud_vis: Vec<VisObjectLists> =
            rig.clouds.iter().map(|source| source.vis.clone()).collect();
        // The visibility-track animate runs on any instance with tracks, so
        // a model with lightning and no cloud file still latches its kind-3
        // points (the track hide), which the lightning animate reads.
        if cloud_vis.is_empty() {
            cloud_vis.extend(rig.lightnings.iter().map(|file| file.vis.clone()));
        }
        let lightnings = ModelLightning::build_all(&rig.lightnings, colours);
        let (groups, cloths, own_vis) = (rig.groups, rig.cloths, rig.vis);
        // `keep_groups` pushes one table per appended part; a mismatch would
        // pose one part with another's bones, so the rig is dropped instead.
        let (groups, skeleton) = if groups.len() == parts.len() {
            (groups, skeleton)
        } else {
            (Vec::new(), None)
        };
        // A composite gives each part file's emitter a point of its own; a
        // model of one file keeps its file's index.
        let mut clouds = clouds;
        let parsed = skeleton
            .as_ref()
            .and_then(|bytes| SkeletonData::parse(Arc::clone(bytes)).ok());
        let emitter_points = match (lookup, skeleton.as_deref()) {
            (Lookup::Uncompacted, Some(_)) => {
                let first = parsed
                    .as_ref()
                    .map_or(0, |s| s.skeleton().action_points().len());
                ModelCloud::bind_own_points(&mut clouds, first)
            }
            _ => Vec::new(),
        };
        // No tables here: nothing resolves until the loader's
        // `resolve_animations` (the tables come from the game executable).
        let animations = AnimationSet::default();
        let local = crate::geometry::union_bounds(&parts);
        let tracks = parsed.as_ref().map_or(0, |s| {
            let skeleton = s.skeleton();
            let (bytes, count) = (skeleton.vis_track_bytes(), skeleton.vis_track_count());
            VisTracks::parse(bytes, count).map_or(0, |tracks| tracks.tracks.len())
        });
        let vis_hiders = vis_hiders(&parts, &cloths, &own_vis, tracks);
        let see_through = see_through(&parts, &textures, &atlases);
        Self {
            parts,
            groups,
            skeleton,
            parsed,
            lookup,
            animations,
            wielded: Vec::new(),
            textures,
            cubes,
            atlases,
            see_through,
            local,
            cylinders,
            constant_tracks,
            cloths,
            clouds,
            cloud_vis,
            vis_hiders,
            emitter_points,
            lightnings,
            sound_files: Vec::new(),
            additional: Vec::new(),
            additional_parsed: Vec::new(),
            phases: LoadPhases::default(),
            geometry_flags,
            dye_mask,
        }
    }

    /// The model with its `0x0FA8` additional animation files loaded
    /// (per name, relative to the model's own path): each name a file id (the
    /// path-to-id conversion), its runtime form's `0x0FA1`. A name that is not a
    /// file id, or a file that will not load, leaves its slot empty (the client
    /// drops the model; **Eden's**: the slot's sequences keep playing idle).
    pub(super) fn with_additional(
        mut self,
        source: &dyn AssetSource,
        table: Option<&[u8]>,
        cache: &mut LoadCache,
    ) -> Self {
        let Some(table) = table else {
            return self;
        };
        // Each file's `0x0FA1` as the skeleton's merge expanded it, when it
        // did (the load cache's `additional`).
        self.additional = additional_file_ids(table)
            .into_iter()
            .map(|id| id.and_then(|id| cache.additional(source, id, skeleton_of)))
            .collect();
        self.additional_parsed = self
            .additional
            .iter()
            .map(|bytes| {
                bytes
                    .as_ref()
                    .and_then(|b| SkeletonData::parse(Arc::clone(b)).ok())
            })
            .collect();
        // A figure no animation tables resolve (a doll) plays its chosen
        // sequence through this set, which may live in one of these files.
        self.animations =
            std::mem::take(&mut self.animations).with_additional(self.additional_loaded());
        let loaded = self.additional.iter().filter(|s| s.is_some()).count();
        tracing::debug!(
            files = self.additional.len(),
            loaded,
            "agent model: additional animation files"
        );
        self
    }

    /// The model with its skeleton file's `0x0FA6` name table (`names`).
    pub(super) fn with_sound_names(mut self, names: Option<&[u8]>) -> Self {
        self.sound_files = names
            .and_then(|bytes| eden_assets::model::textures::TextureTable::parse(bytes).ok())
            .map_or_default(|table| {
                table
                    .entries()
                    .iter()
                    .map(|entry| entry.file_id().map(eden_assets::map::FileId::get))
                    .collect()
            });
        self
    }

    /// A part-less model of `skeleton` whose `0x0FA6` names resolve to
    /// `sound_files` (tests).
    #[cfg(test)]
    pub(crate) fn skeleton_with_sounds(skeleton: Arc<[u8]>, sound_files: Vec<Option<u32>>) -> Self {
        let mut model = Self::assemble_parts(
            Vec::new(),
            ModelRig::default(),
            Some(skeleton),
            Lookup::Compacted,
            (Vec::new(), Vec::new()),
            Vec::new(),
        );
        model.sound_files = sound_files;
        model
    }

    /// A model of nothing but `clouds` (tests).
    #[cfg(test)]
    pub(crate) fn of_clouds(clouds: Vec<super::super::clouds::CloudSource>) -> Self {
        Self::of_clouds_on(clouds, None)
    }

    /// [`Self::of_clouds`] on `skeleton` (tests).
    #[cfg(test)]
    pub(crate) fn of_clouds_on(
        clouds: Vec<super::super::clouds::CloudSource>,
        skeleton: Option<Arc<[u8]>>,
    ) -> Self {
        let rig = ModelRig {
            clouds,
            ..ModelRig::default()
        };
        let textures = (Vec::new(), Vec::new());
        Self::assemble_parts(
            Vec::new(),
            rig,
            skeleton,
            Lookup::Compacted,
            textures,
            Vec::new(),
        )
    }
}
