//! Walking one model file's chunks and geosets into [`super::GeometryPart`]s.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use eden_assets::animation::vis::VisObjectLists;
use eden_assets::composite::TexBlitId;
use eden_assets::map::{FileId, MapChunks};
use eden_assets::material::amat::Grmt;
use eden_assets::material::{AmatFile, GEOMETRY_CHUNK_ID, MaterialSection};
use eden_assets::model::{
    Lod, MaterialIndex, MeshDesc, Pose, TEXTURE_TABLE_CHUNK_ID, TextureTable, locate_geoset_array,
};
use eden_store::AssetSource;

use super::GeometryPart;
use super::character::compose_palette;
use super::material::{base_texture_of, blend_inputs, dye_mask, layer_slot};
use super::runtime_form::{RuntimeForm, fetch, fetch_runtime_form};
use crate::part_stages::{self, UvAnims};

/// Bytes of one position attribute: three `f32`.
const POSITION_BYTES: usize = 12;

/// Bytes of one index. `MeshDesc::index_width` is `2` for every geoset the
/// format can express.
const INDEX_BYTES: usize = 2;

/// Chunk ids put in one log line before the list is truncated: enough for all
/// of a real container's; the count logged beside the list says when it was not.
pub(super) const LOGGED_CHUNK_IDS: usize = 32;

/// Picks the chunks a model decode reads out of a parsed container: the
/// geometry, the texture table and its declared name count, and the `.amat`
/// name table (`0x0FAD`, which binary materials index).
///
/// The count is the table chunk's **declared** leading `u32` and is not
/// re-derived from the chunk's length.
pub(super) fn model_chunks<'a>(chunks: &MapChunks<'a>) -> ModelChunks<'a> {
    let mut found = ModelChunks::default();
    for chunk in chunks.iter() {
        match raw_chunk_id(chunk.id) {
            GEOMETRY_CHUNK_ID => found.geometry = Some(chunk.bytes),
            TEXTURE_TABLE_CHUNK_ID => {
                found.table = Some(chunk.bytes);
                found.texture_names = leading_u32(chunk.bytes).unwrap_or(0);
            }
            AMAT_TABLE_CHUNK_ID => found.amat_table = Some(chunk.bytes),
            eden_assets::model::SKELETON_CHUNK_ID => found.skeleton = Some(chunk.bytes),
            SOUND_TABLE_CHUNK_ID => found.sound_names = Some(chunk.bytes),
            ADDITIONAL_FILES_CHUNK_ID => found.additional = Some(chunk.bytes),
            _ => {}
        }
    }
    found
}

/// The model's material section (a survey's read); `None` when the file has no
/// geometry chunk or its material area will not parse.
#[cfg(test)]
pub(super) fn model_materials(form: &RuntimeForm) -> Option<MaterialSection> {
    let bytes: &[u8] = form;
    let chunks = MapChunks::parse(bytes).ok()?;
    let found = model_chunks(&chunks);
    MaterialSection::parse(found.geometry?, found.texture_names).ok()
}

/// The model's particle-cloud table and lightning records (the Effect
/// viewer's survey and inspector); `None` when the file has no geometry
/// chunk. A
/// table that will not parse is empty.
pub(crate) fn model_emitter_records(
    form: &RuntimeForm,
) -> Option<(
    Option<eden_assets::particles::ParticleClouds>,
    Vec<eden_assets::model::lightning_record::LightningRecord>,
)> {
    let bytes: &[u8] = form;
    let chunks = MapChunks::parse(bytes).ok()?;
    let found = model_chunks(&chunks);
    let geometry = found.geometry?;
    let clouds = eden_assets::particles::ParticleClouds::of_geometry_chunk(geometry).ok();
    let bolts =
        eden_assets::model::lightning_record::lightning_records(geometry, found.texture_names)
            .unwrap_or_default();
    Some((clouds, bolts))
}

/// What [`model_chunks`] picks out of one container.
#[derive(Default)]
pub(super) struct ModelChunks<'a> {
    pub(super) geometry: Option<&'a [u8]>,
    table: Option<&'a [u8]>,
    pub(super) texture_names: u32,
    pub(super) amat_table: Option<&'a [u8]>,
    /// `0x0FA1`, for the visibility tracks ([`hidden_geosets`]).
    skeleton: Option<&'a [u8]>,
    /// `0x0FA6`, the skeleton's name table: what a sound record resolves to.
    sound_names: Option<&'a [u8]>,
    /// `0x0FA8`, the additional animation files.
    additional: Option<&'a [u8]>,
}

/// The skeleton's additional animation files: `u32 count`, then each name's
/// NUL-terminated UTF-16 units.
pub(crate) const ADDITIONAL_FILES_CHUNK_ID: u32 =
    eden_assets::animation::merge::ADDITIONAL_FILES_CHUNK_ID;

/// The skeleton's name table: `0x0FA5`'s format, the files that sound records
/// name.
pub(crate) const SOUND_TABLE_CHUNK_ID: u32 = 0x0000_0FA6;

/// The geosets a model's **default state** hides: its visibility tracks
/// evaluated for sequence 0 at its start.
///
/// A model can carry several states (a door open and closed) as separate
/// geosets, and the client shows one: its visibility tracks hide the others.
/// Drawing them all is two surfaces in one place fighting for depth. Submodel
/// `i` is geoset `i`.
///
/// **The default:** the live state is the
/// server's; until a prop-animation handler exists Eden takes sequence 0, and
/// the map's placement record carries no state.
///
/// Empty — hide nothing, as before — with no skeleton, no tracks, a sequence
/// in another file, or a chunk that will not decode.
fn hidden_geosets(skeleton: Option<&[u8]>, geometry: &[u8], texture_names: u32) -> BTreeSet<u32> {
    skeleton
        .and_then(|skeleton| {
            eden_assets::animation::vis::default_state(skeleton, geometry, texture_names).ok()
        })
        .map_or_default(|state| state.hidden_submodels())
}

/// The `.amat` name table: `0x0FA5`'s format, indexed by binary record byte 1.
pub(super) const AMAT_TABLE_CHUNK_ID: u32 = 0x0000_0FAD;

/// What a binary material's `.amat` file contributes to its draw.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct BinaryAmat {
    /// The first texture op from `GRSN`; `None` without one (a `DX9S`-only
    /// file).
    pub(crate) op: Option<u32>,
    /// The `GRMT` chunk: band selector and shader-flag bits.
    pub(crate) grmt: Option<Grmt>,
    /// The `GRSN` layers for the stage builder (`crate::part_stages`).
    pub(crate) layers: Option<Arc<[eden_assets::material::stages::StageLayer]>>,
    /// The `DX9S` pass-0 cull word, `None` without a `DX9S` technique;
    /// `crate::cull_mode::binary`.
    pub(crate) dx9s_cull: Option<u32>,
    /// The `DX9S` technique the D3D9 device draws, pass by pass
    /// (`crate::dx9s_material::picked_passes`); `None` without one or when
    /// the chunk is refused.
    pub(crate) dx9s: Option<Arc<[crate::dx9s_material::Dx9sPass]>>,
    /// The `.amat` file id: a model effect's replacement is keyed by it
    /// (`eden_assets::material::amet::Amet::binary`).
    pub(crate) file: Option<u32>,
}

/// Each binary material's [`BinaryAmat`], in binary-material order.
///
/// The default (nothing read) for a material whose `.amat` will not resolve,
/// fetch or parse: the part draws opaque in band 2. Fetched once per distinct
/// file per model.
pub(super) fn binary_amats(
    source: &dyn AssetSource,
    materials: Option<&MaterialSection>,
    amat_table: Option<&[u8]>,
) -> Vec<BinaryAmat> {
    let Some(materials) = materials else {
        return Vec::new();
    };
    let table = amat_table.and_then(|chunk| TextureTable::parse(chunk).ok());
    let mut cache: BTreeMap<u32, BinaryAmat> = BTreeMap::new();
    materials
        .binary
        .materials
        .iter()
        .map(|material| {
            let Some(id) = table
                .as_ref()
                .and_then(|table| table.file_id(material.amat_index))
                .map(FileId::get)
            else {
                return BinaryAmat::default();
            };
            cache
                .entry(id)
                .or_insert_with(|| {
                    let Some(bytes) = fetch(source, id).ok() else {
                        return BinaryAmat::default();
                    };
                    let Some(file) = AmatFile::parse(&bytes).ok() else {
                        return BinaryAmat::default();
                    };
                    BinaryAmat {
                        op: file.tex_ops().and_then(|ops| ops.first().copied()),
                        grmt: file.grmt,
                        layers: eden_assets::material::stages::binary_layers(&bytes)
                            .ok()
                            .map(Arc::from),
                        dx9s_cull: eden_assets::material::dx9s::pass_cull_words(&bytes)
                            .ok()
                            .flatten()
                            .and_then(|words| words.first().copied()),
                        dx9s: crate::dx9s_material::picked_passes(
                            &bytes,
                            crate::dx9s_material::shader_quality(),
                            crate::dx9s_material::DEVICE_CAPS,
                        )
                        .ok()
                        .flatten()
                        .map(Arc::from),
                        file: Some(id),
                    }
                })
                .clone()
        })
        .collect()
}

/// Says what an FFNA container without geometry actually holds, and hands back
/// the reason string.
///
/// **The reason a caller returns is `&'static str`, so it cannot carry any of
/// this** — and *"no geometry"* reads identically for a skeleton, which is
/// expected, for a file whose content changed under its id, and for a wrong
/// file served for the right id. The container type byte and the chunk ids tell
/// the first of those from the other two, and no more.
///
/// The line is `tracing::debug!`, so it does not exist at the default level.
///
/// A container carrying `0x0BB8` is expanded by `bloat_model` before the parse
/// this reports on, so what is left for this function is a container with
/// *neither* form: a skeleton, a texture-only file, or a wrong file served for
/// the right id.
fn report_no_geometry(file_id: u32, bytes: usize, chunks: &MapChunks<'_>) -> &'static str {
    // The list is capped and the count is beside it. The cap is not decoration:
    // `MapChunks::parse` walks records to exhaustion with no count limit and a
    // record is 8 bytes minimum, so this field's natural length is `bytes.len /
    // 8` over input that came off the wire -- a damaged megabyte is 131,000 ids
    // on one line. Real containers hold 4 or 5, so 32 shows everything and
    // makes a truncation obvious when it happens.
    tracing::debug!(
        file_id,
        bytes,
        container_type = chunks.container_type,
        chunk_count = chunks.len(),
        chunks = ?chunks.iter().take(LOGGED_CHUNK_IDS).map(|chunk| raw_chunk_id(chunk.id)).collect::<Vec<_>>(),
        "an FFNA container with no geometry chunk"
    );
    "no 0x0FA0 geometry chunk"
}

/// Fetches one model file id and appends every geoset that decodes to `out`.
///
/// `Ok(n)` with `n >= 1` is *this file drew*; `Err(reason)` is *this file
/// contributed nothing*, with a short reason the caller can put in a report.
/// The reason is `&'static str` rather than an error type on purpose: none of
/// the underlying errors is actionable by the caller — every one of them means
/// *skip this model* — and the caller logs the reason beside the file id
/// (the code that returns an error does not log it).
///
/// Nothing here returns a hard error. The reasons are kept distinct because
/// *"unreadable"*, *"not an FFNA container"* and *"no geometry chunk"* are three
/// different findings about three different subsystems.
#[cfg(test)]
pub(crate) fn load_model_parts(
    source: &dyn AssetSource,
    file_id: u32,
    pose: Option<&Pose>,
    out: &mut Vec<GeometryPart>,
) -> Result<usize, &'static str> {
    load_model_parts_with(source, file_id, pose, out, None)
}

/// [`load_model_parts`], also keeping the model's `0x0FA1` skeleton bytes and
/// each appended part's `GroupTable` in `rig` (map props).
pub(crate) fn load_model_parts_with(
    source: &dyn AssetSource,
    file_id: u32,
    pose: Option<&Pose>,
    out: &mut Vec<GeometryPart>,
    rig: Option<&mut crate::props::animation::ModelRig>,
) -> Result<usize, &'static str> {
    // **The download form is not the renderable form, and the file service
    // serves only the download form.** `fetch_runtime_form` is the one place
    // the expansion happens; see its docs.
    let form = fetch_runtime_form(source, file_id).map_err(|error| error.reason())?;
    decode_model_parts(source, file_id, &form, pose, out, rig)
}

/// [`load_model_parts_with`] over bytes already in the runtime form, for a
/// caller that reads something else out of the same file.
///
/// `source` is still needed: a binary material's `.amat` is a file of its own.
#[allow(
    clippy::too_many_lines,
    reason = "one model file's decode, in the client's order"
)]
pub(crate) fn decode_model_parts(
    source: &dyn AssetSource,
    file_id: u32,
    bytes: &RuntimeForm,
    pose: Option<&Pose>,
    out: &mut Vec<GeometryPart>,
    mut rig: Option<&mut crate::props::animation::ModelRig>,
) -> Result<usize, &'static str> {
    let bytes: &[u8] = bytes;
    let chunks = MapChunks::parse(bytes).map_err(|_| "not an FFNA container")?;

    let ModelChunks {
        geometry,
        table: table_chunk,
        texture_names,
        amat_table,
        skeleton,
        sound_names,
        additional,
    } = model_chunks(&chunks);
    let Some(geometry) = geometry else {
        return Err(report_no_geometry(file_id, bytes.len(), &chunks));
    };

    // **The atlas mapping's input.** Parsed here and not in the caller because
    // it lives in the same chunk the geoset array does, and `None` is a
    // legitimate answer rather than a failure: a model whose material area
    // will not parse still has good geometry, and refusing it over a material
    // would degrade a whole character to nothing for a texture. (Both dialects
    // are read: `texture_layers`.)
    let materials = MaterialSection::parse(geometry, texture_names).ok();
    if let (Some(rig), Some(section)) = (rig.as_deref_mut(), materials.as_ref()) {
        rig.geometry_flags.get_or_insert(section.header.model_flags);
    }

    // **The base-texture mapping's other input**, and the reason it is read
    // here rather than beside the material section: it is a DIFFERENT chunk of
    // the same container, so this is the one place both are in scope.
    //
    // `texture_names` above stays the chunk's DECLARED leading `u32` and is not
    // re-derived from `table.len`: a parsed length would change what
    // `MaterialSection::parse` bounds a texture index against for a table that
    // will not walk.
    //
    // `None` on a model with no `0x0FA5` chunk and on one whose table will not
    // parse. Both draw untextured, for `materials`' reason: refusing a whole
    // model over a texture would degrade geometry to nothing for a picture.
    let textures = table_chunk.and_then(|chunk| TextureTable::parse(chunk).ok());
    if let (Some(rig), Some(section), Some(table)) = (rig.as_deref_mut(), &materials, &textures) {
        rig.dye_mask = rig.dye_mask.or_else(|| dye_mask(section, table));
    }
    let binary_amats = binary_amats(source, materials.as_ref(), amat_table);
    // A composite's part file reads its composite's
    // tracks (the tracks run on the one instance).
    let composite = rig
        .as_deref()
        .and_then(|rig| rig.composite_skeleton.clone());
    let hidden = hidden_geosets(skeleton.or(composite.as_deref()), geometry, texture_names);
    // A part file with no skeleton animates on its composite's skeleton
    // (the lava's texture transform is the live model's channel).
    let uv = match skeleton {
        Some(_) => UvAnims::of_skeleton(skeleton),
        None => rig.as_deref().and_then(|rig| rig.skeleton_uv.clone()),
    };
    // The v-flip flags this geometry's layered layers set. Assumed: a composite
    // part flags its own copy of the skeleton's channels only; the client flags
    // the one shared record.
    let uv = match (uv, materials.as_ref()) {
        (Some(uv), Some(section)) => Some(uv.with_generated_flips(&section.layered)),
        (uv, _) => uv,
    };
    let mut skipped_hidden = 0usize;
    crate::props::animation::ModelRig::keep_skeleton(
        rig.as_deref_mut(),
        skeleton,
        sound_names,
        additional,
    );
    crate::props::animation::ModelRig::keep_vis(
        rig.as_deref_mut(),
        out.len(),
        geometry,
        texture_names,
    );

    let array = match locate_geoset_array(geometry, texture_names) {
        Ok(array) => array,
        Err(error) => {
            let _ = error;
            return Err("the geoset array could not be located");
        }
    };
    let walker = match array.geosets() {
        Ok(walker) => walker,
        Err(error) => {
            let _ = error;
            return Err("the geoset count is refused");
        }
    };

    let mut decoded = 0usize;
    for next in walker {
        // A failed walk is terminal for this part and only this part: the
        // format has no offsets, so there is no position to resynchronise on,
        // and the client discards a model whole on any parse failure. The
        // geosets already appended stay -- they were read before the cursor
        // reached the bad record.
        let geoset = match next {
            Ok(geoset) => geoset,
            Err(error) => {
                tracing::warn!(
                    file_id,
                    decoded,
                    %error,
                    "model part truncated: the geoset walk stopped"
                );
                break;
            }
        };
        if hidden.contains(&geoset.index()) {
            // A posed prop keeps it, hidden until its tracks
            // show it (`PropAnimation::part_hidden`).
            if let Some(rig) = rig.as_deref_mut().filter(|rig| rig.keep_hidden) {
                rig.default_hidden.insert(geoset.index());
            } else {
                skipped_hidden = skipped_hidden.saturating_add(1);
                continue;
            }
        }

        let mut desc = geoset.mesh_desc(Lod::L0);
        let lods = rig
            .as_deref()
            .filter(|rig| rig.keep_lods)
            .and_then(|_| lod_windows(&geoset));
        // The whole stored block: LOD 0 starts it, the reduced ones follow.
        let block_end = |windows: [(u32, u32); 3]| {
            windows
                .into_iter()
                .fold(0, |end, (s, n)| end.max(s.saturating_add(n)))
        };
        let range = lods.map_or_else(|| geoset.lod_range(Lod::L0), |w| 0..block_end(w));
        desc.index_count = range.end;
        let Some(indices) = lod_indices(geoset.index_bytes(), range) else {
            tracing::warn!(
                file_id,
                geoset = geoset.index(),
                "geoset skipped: the LOD range is outside its index block"
            );
            continue;
        };
        let Some((min, max)) = bounds(desc, geoset.vertex_bytes()) else {
            tracing::warn!(
                file_id,
                geoset = geoset.index(),
                "geoset skipped: no finite position could be read"
            );
            continue;
        };

        let palette = compose_palette(pose, &geoset, file_id);
        crate::props::animation::ModelRig::keep_groups(rig.as_deref_mut(), geoset.groups());

        out.push(GeometryPart {
            desc,
            geoset: geoset.index(),
            palette,
            atlas_slot: materials
                .as_ref()
                .and_then(|section| layer_slot(section, geoset.material()))
                .map(TexBlitId::index),
            base_texture: materials
                .as_ref()
                .zip(textures.as_ref())
                .and_then(|(section, table)| base_texture_of(section, table, geoset.material())),
            blend: blend_inputs(materials.as_ref(), &binary_amats, geoset.material()),
            stages: part_stages::of(&materials, &textures, &binary_amats, &geoset, uv.as_ref()),
            vertices: geoset.vertex_bytes().to_vec(),
            seams: super::seams::seam_records(geoset.seam_bytes()),
            indices: indices.to_vec(),
            lods,
            min,
            max,
        });
        decoded = decoded.saturating_add(1);
    }

    let inputs = (&materials, &textures, &binary_amats[..], uv.as_ref());
    let cloths = push_cloth_parts(
        rig.as_deref_mut(),
        (file_id, geometry, texture_names),
        inputs,
        out,
    );
    // An emitter-only model (rain, fireflies) has no geoset and is still a
    // model the client places and animates.
    let emits = rig
        .as_deref()
        .is_some_and(|rig| !rig.clouds.is_empty() || !rig.lightnings.is_empty());

    // Every geoset hidden by the default state is a model drawing nothing on
    // purpose, not a failure: `Ok(0)`, so no caller counts it as refused.
    let decoded = decoded.saturating_add(cloths);
    if decoded == 0 && skipped_hidden == 0 && !emits {
        return Err("no geoset decoded");
    }
    tracing::debug!(file_id, geosets = decoded, "model part decoded");
    Ok(decoded)
}

/// The cloth pieces, each appended as a part drawn with its material (record
/// `+0x08`) and kept on `rig` with its part index and group table, for a caller
/// that simulates them (`rig.cloth`), and the particle clouds
/// ([`cloud_source`]); with `rig.effects` alone, only whether there are any
/// (`rig.has_cloth`). Returns how many pieces.
#[allow(
    clippy::ref_option,
    reason = "the decode's own `Option`s, passed as it holds them"
)]
fn push_cloth_parts(
    rig: Option<&mut crate::props::animation::ModelRig>,
    (file_id, geometry, texture_names): (u32, &[u8], u32),
    (materials, textures, binary_amats, uv): (
        &Option<MaterialSection>,
        &Option<TextureTable<'_>>,
        &[BinaryAmat],
        Option<&UvAnims>,
    ),
    out: &mut Vec<GeometryPart>,
) -> usize {
    let Some(rig) = rig.filter(|rig| rig.cloth || rig.effects) else {
        return 0;
    };
    let inputs = (materials, textures, binary_amats, uv);
    let chunk = (file_id, geometry, texture_names);
    let table = cloud_table(file_id, geometry);
    let cloud_materials = table
        .iter()
        .flat_map(|table| table.clouds.iter().map(|cloud| cloud.material_index))
        .collect();
    let one_level = materials.as_ref().map_or_default(|section| {
        let file_of = |index| textures.as_ref()?.file_id(index).map(FileId::get);
        part_stages::one_level_textures(&section.layered, &file_of, &cloud_materials)
    });
    rig.clouds
        .extend(table.and_then(|table| cloud_source(chunk, table, inputs, &one_level)));
    rig.lightnings
        .extend(lightning_file(chunk, inputs, &one_level));
    let cloths = eden_assets::model::cloth_record::cloth_records(geometry, texture_names)
        .unwrap_or_else(|error| {
            tracing::warn!(file_id, %error, "cloth pieces skipped");
            Vec::new()
        });
    if !rig.cloth {
        rig.has_cloth |= !cloths.is_empty();
        return 0;
    }
    let mut pushed = 0_usize;
    for record in cloths {
        let Some(groups) = record.group_table() else {
            tracing::warn!(file_id, "cloth piece skipped: no group table");
            continue;
        };
        let material = MaterialIndex(u16::try_from(record.material_index).unwrap_or(u16::MAX));
        let Some(mut part) = super::cloth_part::part(&record) else {
            continue;
        };
        if rig.keep_lods {
            super::cloth_part::add_lod(&mut part, &record);
        }
        part.atlas_slot = materials
            .as_ref()
            .and_then(|section| layer_slot(section, material))
            .map(TexBlitId::index);
        part.base_texture = materials
            .as_ref()
            .zip(textures.as_ref())
            .and_then(|(section, table)| base_texture_of(section, table, material));
        part.blend = blend_inputs(materials.as_ref(), binary_amats, material);
        part.stages = part_stages::of_material(
            materials,
            textures,
            binary_amats,
            (material, &part.desc),
            uv,
        );
        rig.cloths.push((out.len(), record));
        rig.groups.push(groups);
        out.push(part);
        pushed = pushed.saturating_add(1);
    }
    pushed
}

/// The client's band for a cloud's layered material whose sort byte is 0 or 11.
const CLOUD_BAND: u8 = 15;

/// The layered sort bytes [`CLOUD_BAND`] replaces.
const CLOUD_BAND_REPLACES: [u8; 2] = [0, 0x0B];

/// What those bytes resolve to on a transparent shader.
const TRANSPARENT_DEFAULT_BAND: u8 = 11;

/// The particle clouds of `geometry`; `None` for a model with none.
fn cloud_table(file_id: u32, geometry: &[u8]) -> Option<eden_assets::particles::ParticleClouds> {
    eden_assets::particles::ParticleClouds::of_geometry_chunk(geometry)
        .inspect_err(|error| tracing::warn!(file_id, %error, "particle clouds skipped"))
        .ok()
        .filter(|table| !table.clouds.is_empty())
}

/// `table`'s clouds, each with its material's draw (layered then binary);
/// `one_level` as [`dynaset_look`]'s.
fn cloud_source(
    (file_id, geometry, texture_names): (u32, &[u8], u32),
    table: eden_assets::particles::ParticleClouds,
    inputs: DecodeInputs<'_, '_>,
    one_level: &BTreeSet<u32>,
) -> Option<crate::agent_model::clouds::CloudSource> {
    use crate::agent_model::clouds::CloudSource;
    let looks = table
        .clouds
        .iter()
        .map(|cloud| dynaset_look(cloud.material_index, true, inputs, one_level))
        .collect::<Option<_>>()?;
    // No lists: no track enables or disables anything here.
    let vis = VisObjectLists::from_geometry(geometry, texture_names)
        .inspect_err(|error| tracing::warn!(file_id, %error, "visibility lists skipped"))
        .unwrap_or_default();
    Some(CloudSource { table, looks, vis })
}

/// The lightning records of `geometry`, each with its material's draw; `None`
/// for a model with none.
fn lightning_file(
    (file_id, geometry, texture_names): (u32, &[u8], u32),
    inputs: DecodeInputs<'_, '_>,
    one_level: &BTreeSet<u32>,
) -> Option<crate::agent_model::lightning::LightningFile> {
    let records = eden_assets::model::lightning_record::lightning_records(geometry, texture_names)
        .inspect_err(|error| tracing::warn!(file_id, %error, "lightning skipped"))
        .ok()?;
    if records.is_empty() {
        return None;
    }
    let looks = records
        .iter()
        .map(|record| dynaset_look(record.material_index, false, inputs, one_level))
        .collect::<Option<_>>()?;
    // The same lists a cloud file keeps, for a model with no cloud.
    let vis = VisObjectLists::from_geometry(geometry, texture_names)
        .inspect_err(|error| tracing::warn!(file_id, %error, "visibility lists skipped"))
        .unwrap_or_default();
    Some(crate::agent_model::lightning::LightningFile {
        records,
        looks,
        vis,
    })
}

/// What a dynaset decode reads: the materials, textures, `.amat`s and the
/// skeleton's UV animations.
type DecodeInputs<'a, 't> = (
    &'a Option<MaterialSection>,
    &'a Option<TextureTable<'t>>,
    &'a [BinaryAmat],
    Option<&'a UvAnims>,
);

/// A cloud's or a lightning's material `index` as its draw: blend, band
/// (`cloud`: the client's cloud band 15), stages and colour ramp id.
/// `one_level`: the model's textures without a mip chain
/// ([`part_stages::one_level_textures`]).
fn dynaset_look(
    index: u32,
    cloud: bool,
    (materials, textures, binary_amats, uv): DecodeInputs<'_, '_>,
    one_level: &BTreeSet<u32>,
) -> Option<crate::agent_model::clouds::CloudLook> {
    use crate::agent_model::clouds::CloudLook;
    let desc = sprite_desc()?;
    let index = MaterialIndex(u16::try_from(index).unwrap_or(u16::MAX));
    let mut blend = blend_inputs(materials.as_ref(), binary_amats, index);
    let section = materials.as_ref();
    let layered = section.and_then(|s| s.layered.materials.get(usize::from(index.0)));
    // An opaque shader clamps band 15 back to 2 (`layered_draw_order`).
    if cloud
        && layered.is_some_and(|m| CLOUD_BAND_REPLACES.contains(&m.sort_raw))
        && blend.band == TRANSPARENT_DEFAULT_BAND
    {
        blend.band = CLOUD_BAND;
    }
    let words = layered
        .map(|m| (m.flags.word1, m.unknown_word))
        .or_else(|| {
            let s = section?;
            let j = usize::from(index.0).checked_sub(s.layered.materials.len())?;
            s.binary
                .materials
                .get(j)
                .map(|m| (m.flags.word1, m.unknown_word))
        });
    // The client draws a dynaset with Z-write off: a written quad punches its
    // rectangle out of every sprite behind.
    let mut state = crate::map_content::geometry::draw_state_of(blend);
    state.depth_write = false;
    Some(CloudLook {
        state,
        alpha_test: crate::map_content::geometry::alpha_test_of(blend),
        stages: part_stages::of_material(materials, textures, binary_amats, (index, &desc), uv)
            .with_one_level(one_level),
        ramp_id: words.and_then(|(word1, word)| CloudLook::ramp_id(word1, word)),
    })
}

/// The cloud vertex (FVF `0x109`: position, colour, one UV set) as
/// the stage builder reads a vertex: what texcoords a cloud stage has.
fn sprite_desc() -> Option<MeshDesc> {
    /// The vertex: `float3`, `D3DCOLOR`, `float2`.
    const STRIDE: u16 = 24;
    /// The UV set's offset.
    const UV_AT: u16 = 16;
    Some(MeshDesc {
        vertex_count: 0,
        stride: std::num::NonZeroU16::new(STRIDE)?,
        position_offset: 0,
        group_offset: None,
        normal_offset: None,
        texcoord0_offset: std::num::NonZeroU16::new(UV_AT),
        texcoord1_offset: None,
        texcoord2_offset: None,
        texcoord3_offset: None,
        texcoord4_offset: None,
        texcoord5_offset: None,
        tangent_offset: None,
        bitangent_offset: None,
        index_count: 0,
        index_width: 2,
    })
}

/// Model `file_id`'s collision geosets (`0x0FA0`), what the walk pick tests a
/// prop against (`crate::pick`). Empty for a model with none.
pub(crate) fn load_collision_geosets(
    source: &dyn AssetSource,
    file_id: u32,
) -> Result<Vec<eden_assets::model::collision::CollisionGeoset>, &'static str> {
    let form = fetch_runtime_form(source, file_id).map_err(|error| error.reason())?;
    let chunks = MapChunks::parse(&form).map_err(|_| "not an FFNA container")?;
    let found = model_chunks(&chunks);
    let geometry = found.geometry.ok_or("no geometry chunk")?;
    eden_assets::model::collision::collision_geosets(geometry, found.texture_names)
        .map_err(|_| "the collision geosets will not walk")
}

/// Model `file_id`'s physical data for the explorer
/// ([`crate::props::physics`]): its collision geosets and every skeleton
/// cylinder record. A model with no skeleton has no cylinders; one whose
/// collision geosets will not walk is an error, as in
/// [`load_collision_geosets`].
pub(crate) fn load_model_physics(
    source: &dyn AssetSource,
    file_id: u32,
) -> Result<crate::props::physics::ModelPhysics, &'static str> {
    let form = fetch_runtime_form(source, file_id).map_err(|error| error.reason())?;
    let chunks = MapChunks::parse(&form).map_err(|_| "not an FFNA container")?;
    let found = model_chunks(&chunks);
    let collision = match found.geometry {
        Some(geometry) => {
            eden_assets::model::collision::collision_geosets(geometry, found.texture_names)
                .map_err(|_| "the collision geosets will not walk")?
        }
        None => Vec::new(),
    };
    Ok(crate::props::physics::ModelPhysics {
        cylinders: found
            .skeleton
            .map_or_default(crate::props::physics::cylinder_records),
        collision,
        walls: model_walls(source, file_id),
    })
}

/// Model `file_id`'s collision component `0xB` points, as the client finds
/// them: its stream 11 when the source keeps streams (the archive), else the
/// download form the source serves. None when neither has them.
fn model_walls(
    source: &dyn AssetSource,
    file_id: u32,
) -> Vec<eden_assets::map::bloat::CollisionPoint> {
    use eden_assets::map::bloat::ModelCollision;
    let id = eden_core::AssetId::from_raw(u64::from(file_id));
    match eden_store::block_on(source.fetch_stream(id, crate::props::physics::COLLISION_STREAM)) {
        Ok(stream) => ModelCollision::from_collision_stream(&stream.bytes).points,
        Err(_) => super::fetch(source, file_id)
            .map_or_default(|served| ModelCollision::from_download_form(&served).points),
    }
}

/// Reassembles a chunk record's 32-bit id from its decoded fields.
///
/// `eden-assets` splits the raw id into `(baseId, variant, stage)` because the
/// **map** chunk space needs the split. A model's chunk ids are compared whole,
/// so this puts it back — the same reconstruction `eden-render`'s test
/// performs, and for the same reason.
pub(super) fn raw_chunk_id(id: eden_assets::map::ChunkId) -> u32 {
    id.base.id() | (u32::from(id.variant) << 24) | (u32::from(id.stage) << 28)
}

/// The leading `u32` of a chunk payload, or `None` if it is shorter than one.
fn leading_u32(bytes: &[u8]) -> Option<u32> {
    let head = bytes.get(..4)?;
    let raw = <[u8; 4]>::try_from(head).ok()?;
    Some(u32::from_le_bytes(raw))
}

/// `geoset`'s three LOD ranges as `(first index, count)` when LOD 1 or 2 is
/// stored apart from LOD 0 (the stream's reduced index buffers) or the
/// geoset hides at the far LOD (its exporter flag bit 0: the client sets it
/// invisible at LOD 2, here a count of 0); `None` when every LOD is LOD 0's
/// range.
fn lod_windows(geoset: &eden_assets::model::Geoset<'_>) -> Option<[(u32, u32); 3]> {
    let window = |lod| {
        let range = geoset.lod_range(lod);
        (range.start, range.end.saturating_sub(range.start))
    };
    let lod0 = window(Lod::L0);
    // An empty reduced LOD keeps the one before it (nothing draws no range).
    let lod1 = Some(window(Lod::L1)).filter(|w| w.1 > 0).unwrap_or(lod0);
    let mut lod2 = Some(window(Lod::L2)).filter(|w| w.1 > 0).unwrap_or(lod1);
    if geoset.exporter_flag() & 1 != 0 {
        lod2.1 = 0;
    }
    (lod0.1 > 0 && (lod1 != lod0 || lod2 != lod0)).then_some([lod0, lod1, lod2])
}

/// The index bytes for one LOD: `index_bytes[2 * range.start .. 2 * range.end]`.
///
/// `None` rather than a panic if the range does not fit, which the walk should
/// already have made unreachable — the range comes out of the same record whose
/// index block was bounded against the buffer.
///
/// Fails on a geoset whose `lod_range` names an index past the end of its own
/// index block.
fn lod_indices(index_bytes: &[u8], range: std::ops::Range<u32>) -> Option<&[u8]> {
    let start = usize::try_from(range.start)
        .ok()?
        .checked_mul(INDEX_BYTES)?;
    let end = usize::try_from(range.end).ok()?.checked_mul(INDEX_BYTES)?;
    index_bytes.get(start..end)
}

/// The axis-aligned bounding box of a geoset's positions, in game world space.
///
/// Computed here rather than in the renderer because `eden_render::Scene::load`
/// takes the box as **the caller's**.
///
/// `None` for a vertex block with no whole vertex in it, a `position_offset` + 12
/// past the stride, or positions that are entirely non-finite (a file may hold
/// `NaN` positions): the caller skips the geoset.
pub(super) fn bounds(desc: MeshDesc, vertices: &[u8]) -> Option<([f32; 3], [f32; 3])> {
    let stride = usize::from(desc.stride.get());
    let start = usize::from(desc.position_offset);
    let end = start.checked_add(POSITION_BYTES)?;

    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for vertex in vertices.chunks_exact(stride) {
        let Some(position) = vertex.get(start..end) else {
            continue;
        };
        for (axis, word) in position.as_chunks::<4>().0.iter().enumerate() {
            let raw = *word;
            let value = f32::from_le_bytes(raw);
            if !value.is_finite() {
                continue;
            }
            let (Some(lo), Some(hi)) = (min.get_mut(axis), max.get_mut(axis)) else {
                continue;
            };
            *lo = lo.min(value);
            *hi = hi.max(value);
        }
    }

    // All six or none: a box with one axis still at infinity is not a box, and
    // handing one to the framing code produces a camera at infinity rather than
    // a visible refusal.
    min.iter()
        .chain(max.iter())
        .all(|value| value.is_finite())
        .then_some((min, max))
}
