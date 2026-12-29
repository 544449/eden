//! A map's `Props` chunk read for the bake: the instance array, its path
//! table, and each instance's baked lightmap (section 6,
//! `eden_assets::map::prop_lightmaps`).

use eden_assets::map::{ChunkTag, MapChunks, PropInstance, PropsChunk};
use eden_store::AssetSource;

use super::{GeometryPart, MapProps, PropPart, bake_instance, fetch};

/// Walks a `Props` path table into one `.dat` file id per entry.
///
/// The table is the **variant-1 sibling** of the `Props` chunk, id
/// `0x2100_0004`, in the path table format: a `u32` signature, a `u8` version,
/// then NUL-terminated UTF-16LE names to the end of the payload.
///
/// ⚠ **The five-byte header is the trap.** `water_shore`'s own constant docs
/// name it: *"a caller that reads a variant-1 chunk as bare UTF-16 gets zero
/// strings"*.
///
/// # Why this re-walks a loop `eden-assets` already has
///
/// `eden_assets::map::water_shore::PathTableWalk` is the same walk and is
/// **private**. What is public is the two signatures, the version, the header
/// length, and `FileId::from_encoded_pair`'s validity rule, so this reuses all
/// of that and re-implements only the loop. If that helper is ever made public,
/// this should call it instead.
///
/// # `None` for an entry that is not a two-unit encoded pair
///
/// The props table holds encoded ids: retail entries are all two-unit pairs
/// that decode. The `None` arm is still here because the format permits a real
/// filename and a hostile file can carry one.
pub(crate) fn props_path_table(payload: &[u8]) -> Option<Vec<Option<u32>>> {
    use eden_assets::map::water_shore::{
        FileId, PATH_TABLE_HEADER_LEN, PATH_TABLE_SIGNATURE_A, PATH_TABLE_SIGNATURE_B,
        PATH_TABLE_VERSION,
    };

    let header = payload.get(..PATH_TABLE_HEADER_LEN)?;
    let signature = u32::from_le_bytes([
        *header.first()?,
        *header.get(1)?,
        *header.get(2)?,
        *header.get(3)?,
    ]);
    if signature != PATH_TABLE_SIGNATURE_A && signature != PATH_TABLE_SIGNATURE_B {
        return None;
    }
    if *header.get(4)? != PATH_TABLE_VERSION {
        return None;
    }

    let mut out = Vec::new();
    let mut at = PATH_TABLE_HEADER_LEN;
    loop {
        let mut units: Vec<u16> = Vec::new();
        loop {
            let Some(pair) = payload.get(at..at.checked_add(2)?) else {
                // The last name ends flush with the payload: the normal end of
                // a retail table.
                return Some(out);
            };
            at = at.checked_add(2)?;
            let unit = u16::from_le_bytes([*pair.first()?, *pair.get(1)?]);
            if unit == 0 {
                break;
            }
            // A name longer than the encoding can be is refused as a name
            // rather than grown without bound: 2 units is an encoded pair and
            // anything else is not one, so there is nothing to gain by
            // collecting the rest of it.
            units.push(unit);
            if units.len() > 64 {
                return Some(out);
            }
        }
        if units.is_empty() {
            return Some(out);
        }
        out.push(match (units.len(), units.first(), units.get(1)) {
            (2, Some(&n0), Some(&n1)) => FileId::from_encoded_pair(n0, n1).map(FileId::get),
            _ => None,
        });
    }
}

/// Reads one map's `Props` instance array and its path table.
///
/// Split out of [`super::load_props`] so that function stays under the line
/// limit, and because chunk **selection** is a different job from the bake:
/// this is where the variant-0/variant-1 distinction lives, and the four
/// reasons it can fail are the four a caller is told about.
#[cfg(test)]
pub(super) fn props_and_table(
    source: &dyn AssetSource,
    file_id: u32,
) -> Result<(PropsChunk, Vec<Option<u32>>), &'static str> {
    props_table_and_lightmaps(source, file_id).map(|(props, table, ..)| (props, table))
}

impl super::MapLoader {
    /// Map `file_id`'s click-pick world ([`crate::pick::MapPick`]): its
    /// terrain, path planes, and the props whose models carry collision
    /// geosets. Here, beside the Props read it reuses; a map with no props
    /// still picks its ground.
    ///
    /// # Errors
    ///
    /// A short reason when the map container will not read.
    pub fn pick(&self, file_id: u32) -> Result<crate::pick::MapPick, &'static str> {
        let source = self.provisioning.source();
        let props = props_table_and_lightmaps(source.as_ref(), file_id).ok();
        let props = props
            .as_ref()
            .map(|(p, table, ..)| (p.props.as_slice(), table.as_slice()));
        crate::pick::MapPick::load(source.as_ref(), file_id, props)
    }

    /// Map `file_id`'s ground for footprints ([`crate::footprints`]): the
    /// terrain grid's height, normal and land type. `None` when the map's
    /// terrain will not load (logged by the loader).
    #[must_use]
    pub fn footprint_ground(
        &self,
        file_id: u32,
    ) -> Option<crate::map_content::foliage::FoliageTerrain> {
        let source = self.provisioning.source();
        crate::map_content::foliage::load_map_foliage(source.as_ref(), file_id)
            .map(|(terrain, _)| terrain)
    }
}

/// A [`MapProps`] with nothing baked yet and inverted bounds for the bake to
/// grow.
pub(super) fn unbaked_props() -> MapProps {
    MapProps {
        min: [f32::INFINITY; 3],
        max: [f32::NEG_INFINITY; 3],
        ..MapProps::default()
    }
}

/// A map's props, their path table, each instance's lightmap file id, and
/// the tagged instances ([`instance_tags`]).
pub(super) type PropsLoad = (
    PropsChunk,
    Vec<Option<u32>>,
    Vec<Option<u32>>,
    Vec<(u16, usize)>,
);

/// [`props_and_table`], each instance's baked lightmap file id, by instance
/// index ([`instance_lightmaps`]), and the tags ([`instance_tags`]).
pub(super) fn props_table_and_lightmaps(
    source: &dyn AssetSource,
    file_id: u32,
) -> Result<PropsLoad, &'static str> {
    with_props(source, file_id, |props, table, data| {
        let count = props.props.len();
        let lightmaps = instance_lightmaps(file_id, data, count, &table);
        let tags = instance_tags(file_id, data, count);
        (props, table, lightmaps, tags)
    })
}

/// [`props_table_and_tags`]' answer: the chunk, the props table, and the
/// instance tags.
type PropsAndTags = (PropsChunk, Vec<Option<u32>>, Vec<(u16, usize)>);

/// The prop index's read ([`crate::props::index`]): the same selection and
/// decode as [`props_table_and_lightmaps`], without section 6's lightmaps.
///
/// # Errors
///
/// The four reasons [`props_table_and_lightmaps`] gives.
pub(crate) fn props_table_and_tags(
    source: &dyn AssetSource,
    file_id: u32,
) -> Result<PropsAndTags, &'static str> {
    with_props(source, file_id, |props, table, data| {
        let tags = instance_tags(file_id, data, props.props.len());
        (props, table, tags)
    })
}

/// Map `file_id`'s `Props` instance array and path table, handed with the
/// instance chunk's bytes (the trailing sections) to `finish`.
fn with_props<R>(
    source: &dyn AssetSource,
    file_id: u32,
    finish: impl FnOnce(PropsChunk, Vec<Option<u32>>, &[u8]) -> R,
) -> Result<R, &'static str> {
    let bytes = fetch(source, file_id).map_err(|_| "fetch failed")?;
    let container = MapChunks::parse(&bytes).map_err(|_| "not a map container")?;

    // Variant 0 is the instance array, variant 1 the path table -- selected by
    // predicate and never by position, for the reason `ChunkId::is_path_table`
    // records: the variant-1 chunk is LAST in most maps, so "the last chunk
    // with this tag" gets the table and never sees the data.
    let chunk = container
        .by_tag(ChunkTag::Props)
        .filter(|chunk| !chunk.id.is_path_table())
        .last()
        .ok_or("no props chunk")?;
    let mut props = PropsChunk::parse(chunk.bytes).map_err(|_| "props would not decode")?;
    // A few map containers land here: they carry an instance array and no
    // table, so no instance can name a model. Reported as its own reason
    // rather than as an empty draw.
    let mut table = container
        .by_tag(ChunkTag::Props)
        .filter(|chunk| chunk.id.is_path_table())
        .last()
        .and_then(|chunk| props_path_table(chunk.bytes))
        .ok_or("no props path table")?;
    // The pair replaces the map's props; the map's own
    // trailing sections (lightmaps, tags) name its instances, not these.
    if let Some(view) = super::model_view::ModelView::requested() {
        view.stage(&mut props.props, &mut table);
        return Ok(finish(props, table, &[]));
    }
    Ok(finish(props, table, chunk.bytes))
}

/// Section 4's `(tag, instance)` pairs (`eden_assets::map::prop_lightmaps::tags`)
/// naming one of `count` instances; a record past `count` is dropped. A section
/// 4 that will not parse tags nothing and warns.
fn instance_tags(file_id: u32, data: &[u8], count: usize) -> Vec<(u16, usize)> {
    match eden_assets::map::prop_lightmaps::tags(data) {
        Ok(records) => records
            .into_iter()
            .map(|record| (record.tag, usize::from(record.prop)))
            .filter(|&(_, prop)| prop < count)
            .collect(),
        Err(error) => {
            tracing::warn!(file_id, %error, "prop tags skipped");
            Vec::new()
        }
    }
}

/// Each of `count` instances' lightmap file id: section 6's records resolved
/// through `table`, the path table the models use. A record naming a prop
/// past `count`, or a name past the table, sets nothing. A section 6 that will
/// not parse lights nothing and warns: the props still draw, with their
/// models' own bakes.
fn instance_lightmaps(
    file_id: u32,
    data: &[u8],
    count: usize,
    table: &[Option<u32>],
) -> Vec<Option<u32>> {
    let mut lightmaps = vec![None; count];
    match eden_assets::map::prop_lightmaps::lightmaps(data) {
        Ok(records) => {
            for record in records {
                let file = table.get(usize::from(record.name)).copied().flatten();
                if let Some(slot) = lightmaps.get_mut(usize::from(record.prop)) {
                    *slot = file;
                }
            }
        }
        Err(error) => tracing::warn!(file_id, %error, "prop lightmaps skipped"),
    }
    lightmaps
}

/// Bakes every part of `template` for one instance, `placed` = `(model id,
/// instance index)`, each with the instance's lightmap out of `lightmaps`
/// ([`instance_lightmaps`], by instance index; [`bake_lit`]).
pub(super) fn add_lit_instance(
    out: &mut MapProps,
    template: &[GeometryPart],
    prop: &PropInstance,
    placed: (u32, usize),
    lightmaps: &[Option<u32>],
) {
    let (model_id, index) = placed;
    let lightmap = lightmaps.get(index).copied().flatten();
    for part in template {
        super::add_instance(out, bake_lit(part, prop, lightmap), (model_id, index, part));
    }
}

/// [`bake_instance`] for an instance whose lightmap is `lightmap`, kept only
/// where the part's material has a plate stage to sample it
/// (`crate::part_stages::PartStage::plate`).
fn bake_lit(part: &GeometryPart, prop: &PropInstance, lightmap: Option<u32>) -> PropPart {
    let mut baked = bake_instance(part, prop);
    baked.lightmap = lightmap.filter(|_| baked.stages.has_plate());
    baked
}

#[cfg(test)]
mod tests {
    use eden_assets::map::PropsChunk;
    use eden_assets::map::prop_lightmaps::{
        LIGHTMAP_LEAD, SECTION_END, SECTION_LIGHTMAPS, SECTION_PROPS, VERSION_MIN,
    };
    use eden_assets::map::props::PROPS_MAGIC;
    use eden_assets::model::MeshDesc;

    use super::{add_lit_instance, instance_lightmaps, unbaked_props};
    use crate::geometry::GeometryPart;
    use crate::part_stages::{
        MaterialStages, PartArg, PartArgRef, PartChannel, PartStage, PartStages, PartTexCoord,
    };

    fn section(tag: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        out.extend_from_slice(&u32::try_from(body.len()).unwrap_or(0).to_le_bytes());
        out.extend_from_slice(body);
        out
    }

    /// A `Props` chunk of `count` identity instances at the origin, and a
    /// section 6 of `records` (`prop`, `name`).
    fn props_chunk(count: u16, records: &[(u16, u16)]) -> Vec<u8> {
        let mut array = count.to_le_bytes().to_vec();
        for _ in 0..count {
            array.extend_from_slice(&0_u16.to_le_bytes()); // filename index
            for v in [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0] {
                array.extend_from_slice(&v.to_le_bytes()); // position, A, B, scale, unknown
            }
            array.extend_from_slice(&[0, 0]); // flags, no footprint
        }
        let mut six = vec![LIGHTMAP_LEAD];
        six.extend_from_slice(&u16::try_from(records.len()).unwrap_or(0).to_le_bytes());
        for (prop, name) in records {
            six.extend_from_slice(&prop.to_le_bytes());
            six.extend_from_slice(&name.to_le_bytes());
        }
        let mut out = PROPS_MAGIC.to_le_bytes().to_vec();
        out.push(VERSION_MIN);
        out.extend(section(SECTION_PROPS, &array));
        out.extend(section(SECTION_LIGHTMAPS, &six));
        out.extend(section(SECTION_END, &[]));
        out
    }

    /// An empty geoset whose pass 0 is one textured stage, a plate or not.
    fn part(plate: bool) -> GeometryPart {
        let texture = PartArgRef {
            source: PartArg::Texture,
            complement: false,
        };
        let channel = PartChannel {
            d3d_op: 2,
            arg1: texture,
            arg2: texture,
        };
        let stages = PartStages {
            stages: vec![PartStage {
                colour: channel,
                alpha: channel,
                slot: Some(0),
                tex_coord: PartTexCoord::Uv(1),
                plate,
                blit: None,
                transform: None,
                matrix: false,
                address: crate::part_stages::StageAddress::WRAP,
            }],
            textures: vec![Some(9)],
            multi_pass: false,
            tfactor_halved: false,
            uv_anims: None,
            tfactor_track: None,
            later: Vec::new(),
        };
        GeometryPart {
            palette: None,
            geoset: 0,
            desc: MeshDesc {
                vertex_count: 0,
                stride: std::num::NonZeroU16::new(24).expect("24 is not zero"),
                position_offset: 0,
                group_offset: None,
                normal_offset: None,
                texcoord0_offset: None,
                texcoord1_offset: None,
                texcoord2_offset: None,
                texcoord3_offset: None,
                texcoord4_offset: None,
                texcoord5_offset: None,
                tangent_offset: None,
                bitangent_offset: None,
                index_count: 0,
                index_width: 2,
            },
            atlas_slot: None,
            base_texture: None,
            blend: crate::geometry::BlendInputs::default(),
            stages: MaterialStages::of_plain(stages),
            vertices: Vec::new(),
            seams: Vec::new(),
            indices: Vec::new(),
            lods: None,
            min: [0.0; 3],
            max: [0.0; 3],
        }
    }

    /// **Section 6 reaches `MapProps::part_lightmap`** through
    /// `add_lit_instance`, the bake `load_props_with` calls per instance: prop
    /// 0's record names table entry 1, so its plate part takes that file and
    /// its plain part none; prop 1 has no record; prop 2's record names past
    /// the table; a record for prop 7 (of 3) is ignored. Fails on the records
    /// never applied (every part `None`, the lightmap not passed to the bake),
    /// the plate filter dropped (the plain part lit), an out-of-range prop
    /// indexing anyway.
    #[test]
    fn section_six_lights_the_plate_part_of_its_prop_only() {
        let bytes = props_chunk(3, &[(0, 1), (2, 5), (7, 0)]);
        let props = PropsChunk::parse(&bytes).expect("the fixture parses");
        let table = [Some(100), Some(200)];
        let lightmaps = instance_lightmaps(1, &bytes, props.props.len(), &table);
        assert_eq!(lightmaps, [Some(200), None, None]);

        let mut out = unbaked_props();
        let template = [part(true), part(false)];
        for (index, prop) in props.props.iter().enumerate() {
            add_lit_instance(&mut out, &template, prop, (5, index), &lightmaps);
        }
        let lit: Vec<Option<u32>> = (0..out.parts.len()).map(|i| out.part_lightmap(i)).collect();
        assert_eq!(lit, [Some(200), None, None, None, None, None]);
    }
}
