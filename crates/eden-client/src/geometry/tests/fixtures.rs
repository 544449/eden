//! The synthetic archive: a source over fixed bytes, composite data, geosets and model files.

use std::collections::HashMap;

use eden_assets::composite::{COMPOSITE_DATA_FILE_ID, PRESENCE_MASK};
use eden_assets::map::MAGIC;
use eden_assets::material::{GEOMETRY_CHUNK_ID, GEOMETRY_VERSION, MIN_CHUNK_LEN};
use eden_assets::model::{GEOSET_COUNT_OFFSET, GEOSET_RECORD_LEN, TEXTURE_TABLE_CHUNK_ID};
use eden_core::AssetId;
use eden_store::{
    Asset, AssetSource, BoxFuture, Completion, FetchRequest, Presence, Provenance, StoreError,
    Verification,
};
use std::sync::Arc;
use std::sync::mpsc::SyncSender;

/// Professions per race in the composite data file's list section.
const CHAR_PROFESSIONS: usize = 11;

/// Composite types per profession.
const COMPOSITE_TYPES: usize = 20;

/// The `dat_fvf` giving `POSITION | GROUP | NORMAL`: position at 0, group at
/// 12, normal at 16, stride 28. The layout the client requires of every geoset
/// entering a character combine.
const DAT_FVF: u32 = 0x0007;

/// The stride `DAT_FVF` produces.
pub(super) const STRIDE: usize = 28;

/// A source serving a fixed map of file id to bytes, and `NotFound` for
/// anything else.
///
/// **Fixture bytes only.** Nothing in this module reads a `.dat`: the whole
/// point of the seam is that the decode path is provable with no archive.
#[derive(Debug, Default)]
pub(crate) struct FakeSource {
    pub(super) files: HashMap<u32, Vec<u8>>,
}

/// Builds a composite data file: `race_count`, then one count-prefixed id
/// list per (race, profession, composite type), then the sparse item
/// records.
/// `lists` is keyed by `(race, profession, type)`; every unnamed list is
/// empty. `records` is `(flags, fields)`, the fields scattered by the flags
/// word's 11-bit presence mask.
pub(super) fn composite_data(
    races: usize,
    lists: &[((usize, usize, usize), &[u16])],
    records: &[(u32, &[u32])],
) -> Vec<u8> {
    let mut out = vec![races as u8];
    for race in 0..races {
        for profession in 0..CHAR_PROFESSIONS {
            for composite_type in 0..COMPOSITE_TYPES {
                let ids = lists
                    .iter()
                    .find(|(key, _)| *key == (race, profession, composite_type))
                    .map_or(&[][..], |(_, ids)| *ids);
                out.extend_from_slice(&(ids.len() as u16).to_le_bytes());
                for id in ids {
                    out.extend_from_slice(&id.to_le_bytes());
                }
            }
        }
    }
    for (flags, fields) in records {
        out.extend_from_slice(&flags.to_le_bytes());
        assert_eq!(
            (flags & PRESENCE_MASK).count_ones() as usize,
            fields.len(),
            "the presence mask and the field list must agree"
        );
        for field in *fields {
            out.extend_from_slice(&field.to_le_bytes());
        }
    }
    out
}

/// An item record naming `geometry` for **both** sexes: presence bits 0
/// (word 1, sex 0) and 5 (word 6, sex 1).
pub(super) fn item(geometry: u32) -> (u32, Vec<u32>) {
    ((1 << 0) | (1 << 5), vec![geometry, geometry])
}

/// [`item`] as a worn piece: an armour type (`14`), which a summary piece must have, and an
/// overlay, so it adds a part rather than replacing the base one there.
fn worn_item(geometry: u32) -> (u32, Vec<u32>) {
    let (flags, fields) = item(geometry);
    (
        (WORN_COMPOSITE_TYPE << 22) | eden_assets::composite::ITEM_FLAG_OVERLAY | flags,
        fields,
    )
}

/// The armour type [`worn_item`] declares.
const WORN_COMPOSITE_TYPE: u32 = 14;

/// The one triangle of a fixture geoset that needs no particular shape: its
/// box is known.
pub(super) const TRIANGLE: [[f32; 3]; 3] = [[1.0, 2.0, -3.0], [-4.0, 5.0, 6.0], [0.0, 0.0, 0.0]];

/// One geoset record and its payload: `count` position-only-plus-normal
/// vertices at the given coordinates, three indices, one group naming one
/// transform.
fn geoset_record(positions: &[[f32; 3]]) -> Vec<u8> {
    geoset_record_for_material(0, positions)
}

/// [`geoset_record`], with the record's `material` field set.
///
/// The field is a per-geoset index into the chunk's material array, which
/// is what makes the atlas mapping per material layer rather than per
/// sub-model: two geosets of one model file routinely name two materials.
pub(super) fn geoset_record_for_material(material: u16, positions: &[[f32; 3]]) -> Vec<u8> {
    geoset_record_with_uv(material, positions, false)
}

/// [`geoset_record_for_material`], with a UV set 0 (`(0, 0)` per vertex)
/// when `uv`: what a material's stage program needs to build at all.
fn geoset_record_with_uv(material: u16, positions: &[[f32; 3]], uv: bool) -> Vec<u8> {
    let vertex_count = positions.len() as u32;
    let mut out = vec![0u8; GEOSET_RECORD_LEN];
    out[0x00..0x02].copy_from_slice(&material.to_le_bytes()); // material
    out[0x04..0x08].copy_from_slice(&3u32.to_le_bytes()); // index_count_lod0
    out[0x08..0x0C].copy_from_slice(&3u32.to_le_bytes()); // lod1, deduped
    out[0x0C..0x10].copy_from_slice(&3u32.to_le_bytes()); // lod2, deduped
    out[0x10..0x14].copy_from_slice(&vertex_count.to_le_bytes());
    // DAT bit 0x10 is `GR_FVF_TEXCOORD0` (`fvf::dat_fvf_to_gr_fvf`).
    let fvf = if uv { DAT_FVF | 0x10 } else { DAT_FVF };
    out[0x14..0x18].copy_from_slice(&fvf.to_le_bytes());
    out[0x18..0x1C].copy_from_slice(&1u32.to_le_bytes()); // group_count
    out[0x1C..0x20].copy_from_slice(&1u32.to_le_bytes()); // transform_id_count
    out[0x20..0x24].copy_from_slice(&0u32.to_le_bytes()); // seam_count

    // Indices: three of them, all LODs sharing the one stored range.
    for index in 0u16..3 {
        out.extend_from_slice(&index.to_le_bytes());
    }
    // Vertices: position, group, normal.
    for position in positions {
        for axis in position {
            out.extend_from_slice(&axis.to_le_bytes());
        }
        out.extend_from_slice(&0u32.to_le_bytes());
        for axis in [0.0f32, 0.0, 1.0] {
            out.extend_from_slice(&axis.to_le_bytes());
        }
        if uv {
            out.extend_from_slice(&[0u8; 8]);
        }
    }
    // One group naming one transform.
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out
}

/// A `0x0FA0` geometry chunk: the `0x54` header declaring no materials and
/// no optional sections, then the geoset array.
fn geometry_chunk(geosets: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0u8; MIN_CHUNK_LEN];
    out[0x00..0x04].copy_from_slice(&GEOMETRY_VERSION.to_le_bytes());
    out[0x08] = 0; // no 0x2E table, no 0x30 table
    let count = geosets.len() as u32;
    out[GEOSET_COUNT_OFFSET..GEOSET_COUNT_OFFSET + 4].copy_from_slice(&count.to_le_bytes());
    for geoset in geosets {
        out.extend_from_slice(geoset);
    }
    out
}

/// One fixture layer: its **raw array-6 op byte**, its **array-5 texture
/// index**, and its **raw array-1 texture flags**.
///
/// One record rather than three parallel slices because the three are read
/// together — the op decides whether a composite slot is named, the index
/// decides which `0x0FA5` entry the base texture comes from, and the flags
/// decide whether the index is bounds-checked at all — and a fixture whose
/// parts could be misaligned would be a fixture that proves the wrong join.
pub(super) type FixtureLayer = (u8, u8, u16);

/// The raw array-1 value whose decode carries `TexFlags::TEXTURE_BOUND_EXEMPT` (disk bit 4):
/// the only way a layer naming an index past the table's count survives
/// `MaterialSection::parse`.
pub(super) const TEX_FLAGS_BOUND_EXEMPT: u16 = 0x0010;

/// A [`FixtureLayer`] and its **raw array-4 byte**, the one `texOps[]` is
/// read from after `ARRAY4_TABLE`.
///
/// Kept apart from [`FixtureLayer`] so the atlas and base-texture rows,
/// which say nothing about blending, keep array 4 at `0`.
pub(super) type OpFixtureLayer = (FixtureLayer, u8);

/// Every layer of `materials` with array 4 at `0`.
fn with_zero_ops(materials: &[&[FixtureLayer]]) -> Vec<Vec<OpFixtureLayer>> {
    materials
        .iter()
        .map(|layers| layers.iter().map(|&layer| (layer, 0)).collect())
        .collect()
}

/// The layered material section for a chunk whose materials each own the
/// layers named by one `Vec` of [`OpFixtureLayer`]s.
///
/// The dialect stores its six per-layer fields as consecutive arrays rather
/// than interleaved, so this writes the material records first and then each
/// array whole. Arrays 1, 4, 5 and 6 vary per case; the other two are held
/// at the values that make the parse succeed and say nothing — UV set `0`
/// (not a generated coordinate, so the texgen invariant does not engage) and
/// no texgen matrix.
fn layered_section_with_ops(materials: &[Vec<OpFixtureLayer>]) -> Vec<u8> {
    let mut out = Vec::new();
    for layers in materials {
        out.push(0); // flags
        out.push(0); // sort band, the default
        out.extend_from_slice(&0u32.to_le_bytes()); // the unread word
        out.push(0); // pixel shader; 8 is the one reserved value
        out.push(u8::try_from(layers.len()).expect("a fixture material owns few layers"));
    }
    let total: usize = materials.iter().map(Vec::len).sum();
    for layers in materials {
        for ((_, _, tex_flags), _) in layers {
            out.extend_from_slice(&tex_flags.to_le_bytes()); // array 1
        }
    }
    out.extend(std::iter::repeat_n(0u8, total)); // array 2: UV set 0
    for _ in 0..total {
        out.extend_from_slice(&0u32.to_le_bytes()); // array 3: no texgen
    }
    for layers in materials {
        for (_, raw_op) in layers {
            out.push(*raw_op); // array 4: THE RAW OPS
        }
    }
    for layers in materials {
        for ((_, texture, _), _) in layers {
            out.push(*texture); // array 5: THE TEXTURE INDICES
        }
    }
    for layers in materials {
        for ((combine, _, _), _) in layers {
            out.push(*combine); // array 6: THE COMBINE BYTES
        }
    }
    out
}

/// A `0x0FA0` chunk carrying a layered material section, then the geosets.
///
/// `materials` is one slice of [`FixtureLayer`]s per material, in file
/// order; a geoset's `material` field indexes into it.
pub(super) fn geometry_chunk_with_materials(
    materials: &[&[FixtureLayer]],
    geosets: &[Vec<u8>],
) -> Vec<u8> {
    geometry_chunk_with_op_materials(&with_zero_ops(materials), geosets)
}

/// [`geometry_chunk_with_materials`] with each layer's array-4 byte given.
pub(super) fn geometry_chunk_with_op_materials(
    materials: &[Vec<OpFixtureLayer>],
    geosets: &[Vec<u8>],
) -> Vec<u8> {
    let layers: usize = materials.iter().map(Vec::len).sum();
    let mut out = vec![0u8; MIN_CHUNK_LEN];
    out[0x00..0x04].copy_from_slice(&GEOMETRY_VERSION.to_le_bytes());
    out[0x08] = 0; // no 0x2E table, no 0x30 table
    out[0x18] = u8::try_from(materials.len()).expect("a fixture declares few materials");
    out[0x1C] = u8::try_from(layers).expect("a fixture declares few layers");
    // The op selector is what puts array 6 in the file at all. At `0` the
    // array is absent and EVERY layer decodes to `COMBINE_DEFAULT`, which is
    // the sentinel -- so a fixture that left this zero would assert `None`
    // everywhere and pass against any mapping whatsoever.
    out[0x20..0x24].copy_from_slice(&1u32.to_le_bytes());
    let count = geosets.len() as u32;
    out[GEOSET_COUNT_OFFSET..GEOSET_COUNT_OFFSET + 4].copy_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&layered_section_with_ops(materials));
    for geoset in geosets {
        out.extend_from_slice(geoset);
    }
    out
}

/// An FFNA container holding the given `(chunk id, payload)` records.
pub(super) fn ffna(chunks: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    out.push(0); // container type, carried uninterpreted
    for (id, payload) in chunks {
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(payload);
    }
    out
}

/// Encodes a `.dat` file id back into the `(n0, n1)` pair a `0x0FA5` entry
/// holds. The inverse of `eden_assets::map::FileId::from_encoded_pair`.
///
/// The same arithmetic `eden-assets`' own water/shore fixtures use, because
/// it is the same encoding: `id = n0 + n1 * 0xff00 - 0xff00ff`, valid only
/// while both units clear `0xff`.
fn encode_file_id(id: u32) -> (u16, u16) {
    let value = id + 0x00ff_00ff;
    let mut n1 = value / 0xff00;
    let mut n0 = value - n1 * 0xff00;
    if n0 <= 0xff {
        n1 -= 1;
        n0 += 0xff00;
    }
    (
        u16::try_from(n0).expect("a fixture id encodes"),
        u16::try_from(n1).expect("a fixture id encodes"),
    )
}

/// A `0x0FA5` texture-reference table: a `u32` count, then one
/// NUL-terminated UTF-16LE entry each.
///
/// `Some(id)` writes the encoded pair; `None` writes the **empty** entry,
/// which is 14.5 % of retail entries and which must hold its slot — a
/// builder that skipped it would renumber every entry after it, which is
/// exactly the uniform defect the parse's own tests exist to catch.
pub(crate) fn texture_table(entries: &[Option<u32>]) -> Vec<u8> {
    let mut out = (entries.len() as u32).to_le_bytes().to_vec();
    for entry in entries {
        if let Some(id) = entry {
            let (n0, n1) = encode_file_id(*id);
            out.extend_from_slice(&n0.to_le_bytes());
            out.extend_from_slice(&n1.to_le_bytes());
        }
        out.extend_from_slice(&0u16.to_le_bytes()); // the terminator
    }
    out
}

/// A model file with one geoset whose positions span a known box.
///
/// `pub(crate)` so [`crate::scene::geometry`]'s tests can serve the same
/// known-good bytes; both modules call the same decoder, and a second copy
/// of this builder would be a second chance to get the format wrong.
pub(crate) fn model_file() -> Vec<u8> {
    let geoset = geoset_record(&TRIANGLE);
    ffna(&[
        (TEXTURE_TABLE_CHUNK_ID, 0u32.to_le_bytes().to_vec()),
        (GEOMETRY_CHUNK_ID, geometry_chunk(&[geoset])),
    ])
}

/// [`model_file`] with one particle cloud of one emitter, and its geoset only
/// when `geoset` says so.
pub(crate) fn model_file_with_cloud(geoset: bool) -> Vec<u8> {
    use eden_assets::particles::{
        CLOUD_COUNT_OFFSET, CLOUD_STRIDE, EMITTER_STRIDE, TABLE_SIZE_OFFSET,
    };
    /// The cloud record's emitter count.
    const EMITTERS: usize = 0x50;
    let shape = geoset_record(&TRIANGLE);
    let mut geometry = geometry_chunk(if geoset {
        std::slice::from_ref(&shape)
    } else {
        &[]
    });
    let table = CLOUD_STRIDE + EMITTER_STRIDE;
    let mut put = |at: usize, value: usize| {
        let value = u32::try_from(value).expect("a small count");
        geometry[at..at + 4].copy_from_slice(&value.to_le_bytes());
    };
    put(TABLE_SIZE_OFFSET, table);
    put(CLOUD_COUNT_OFFSET, 1);
    put(CLOUD_COUNT_OFFSET + 4, 1);
    let cloud = geometry.len();
    geometry.resize(cloud + table, 0);
    geometry[cloud + EMITTERS] = 1;
    ffna(&[
        (TEXTURE_TABLE_CHUNK_ID, 0u32.to_le_bytes().to_vec()),
        (GEOMETRY_CHUNK_ID, geometry),
    ])
}

/// [`model_file`] with a `0x0FA5` table of `entries` and one geoset per
/// element of `indices`, each owning one material whose **layer 0** names
/// that table index.
///
/// `pub(crate)` for [`crate::scene::geometry`]'s tests, for [`model_file`]'s
/// reason: a scene model and a character part are the same bytes through
/// the same decoder, and a second builder would be a second chance to get
/// the layered dialect's parallel arrays wrong.
///
/// Every layer's combine op is `0`, the "no blit texture" sentinel, as environment layers
/// carry.
pub(crate) fn model_file_with_base_textures(entries: &[Option<u32>], indices: &[u8]) -> Vec<u8> {
    let materials: Vec<Vec<FixtureLayer>> =
        indices.iter().map(|index| vec![(0, *index, 0)]).collect();
    let refs: Vec<&[FixtureLayer]> = materials.iter().map(Vec::as_slice).collect();
    let geosets: Vec<Vec<u8>> = (0..indices.len())
        .map(|index| {
            geoset_record_for_material(
                u16::try_from(index).expect("a fixture declares few geosets"),
                &TRIANGLE,
            )
        })
        .collect();
    ffna(&[
        (TEXTURE_TABLE_CHUNK_ID, texture_table(entries)),
        (
            GEOMETRY_CHUNK_ID,
            geometry_chunk_with_materials(&refs, &geosets),
        ),
    ])
}

/// [`model_file`] with a `0x0FA5` table of `entries` and ONE geoset whose one
/// material owns a layer per element of `indices`, layer `k` naming table
/// index `indices[k]` (combine `0`, flags `0`, array 4 `0`), for
/// [`crate::scene::geometry`]'s tests: a material whose stage program samples
/// more than its layer 0.
pub(crate) fn model_file_with_layers(entries: &[Option<u32>], indices: &[u8]) -> Vec<u8> {
    let layers: Vec<FixtureLayer> = indices.iter().map(|index| (0, *index, 0)).collect();
    let geoset = geoset_record_with_uv(0, &TRIANGLE, true);
    ffna(&[
        (TEXTURE_TABLE_CHUNK_ID, texture_table(entries)),
        (
            GEOMETRY_CHUNK_ID,
            geometry_chunk_with_materials(&[&layers], &[geoset]),
        ),
    ])
}

/// The five geometry file ids `PREGAME_APPEARANCE_WORD` resolves to: the
/// skeleton (composite type 1) and the four base-body types 3, 4, 5, 6.
///
/// Race 0, profession 1, so every list lives at `(0, 1, type)`.
pub(super) const RESOLVED_TYPES: [usize; 5] = [1, 3, 4, 5, 6];

/// `.dat` file ids the fixture gives those five parts.
pub(super) const PART_FILE_IDS: [u32; 5] = [1001, 1003, 1004, 1005, 1006];

/// `.dat` file ids for the three worn items the armoured capture names.
///
/// Their **composite item ids** are `ARMOURED_WORN` — 6, 7 and 8, which
/// are the next three records after the five base parts, because a
/// composite item id is an index into the item table.
pub(super) const WORN_FILE_IDS: [u32; 3] = [2006, 2007, 2008];

/// A composite data file resolving `PREGAME_APPEARANCE_WORD` to
/// [`PART_FILE_IDS`].
pub(super) fn resolvable_composite_data() -> Vec<u8> {
    // Item id 0 has no record by definition, so the records start at index 1
    // and the ids do too.
    let lists: Vec<((usize, usize, usize), &[u16])> = RESOLVED_TYPES
        .iter()
        .zip(&[[1_u16], [2], [3], [4], [5]])
        .map(|(&composite_type, id)| ((0, 1, composite_type), &id[..]))
        .collect();

    // Item id 1..=5 are the base parts and 6..=8 the worn ones, in that
    // order, because the item lookup indexes this table by id.
    let items: Vec<(u32, Vec<u32>)> = std::iter::once((0u32, Vec::new()))
        .chain(
            PART_FILE_IDS
                .iter()
                .map(|&file_id| item(file_id))
                .chain(WORN_FILE_IDS.iter().map(|&file_id| worn_item(file_id))),
        )
        .collect();
    let records: Vec<(u32, &[u32])> = items
        .iter()
        .map(|(flags, fields)| (*flags, fields.as_slice()))
        .collect();

    composite_data(1, &lists, &records)
}

/// A source serving the composite data file and every part's model file.
pub(super) fn full_source() -> FakeSource {
    let mut source =
        FakeSource::default().with(COMPOSITE_DATA_FILE_ID, resolvable_composite_data());
    for file_id in PART_FILE_IDS.iter().chain(WORN_FILE_IDS.iter()) {
        source = source.with(*file_id, model_file());
    }
    source
}

/// A `0x0BB9` with one keyless root bone and one segment: the smallest
/// skeleton a pose can be built from, in the download form.
/// (`Skeleton::parse` refuses a skeleton with no sequence, and a segment
/// is what `bloat_animation` turns into one.)
pub(crate) fn one_bone_bb9() -> Vec<u8> {
    let mut out = Vec::new();
    // The 44-byte header: version 0x26, flags 0x0010 (a bone section
    // follows), one segment at `+0x18`, every other count zero.
    for word in [0x26u32, 0, 0x0010, 0, 0, 0, 1, 0, 0, 0, 0] {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.extend_from_slice(&1u32.to_le_bytes()); // one bone
    out.extend_from_slice(&0u32.to_le_bytes()); // the section's second word
    for axis in [0.0f32; 3] {
        out.extend_from_slice(&axis.to_le_bytes()); // pivot
    }
    out.extend_from_slice(&0u32.to_le_bytes()); // hierarchy word
    for _ in 0..3 {
        out.extend_from_slice(&0u16.to_le_bytes()); // no keys on any track
    }
    // The segment: id, start, end, two bytes, an f32, a u32 (0x16 bytes).
    for word in [0x1000u32, 0, 50] {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.extend_from_slice(&[1, 2]);
    out.extend_from_slice(&0.5f32.to_le_bytes());
    out.extend_from_slice(&7u32.to_le_bytes());
    out
}

impl FakeSource {
    pub(crate) fn with(mut self, file_id: u32, bytes: Vec<u8>) -> Self {
        self.files.insert(file_id, bytes);
        self
    }
}

impl AssetSource for FakeSource {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        let id = req.id;
        let found = u32::try_from(id.raw())
            .ok()
            .and_then(|file_id| self.files.get(&file_id))
            .cloned();
        Box::pin(async move {
            match found {
                Some(bytes) => Ok(Asset {
                    id,
                    bytes: Arc::from(bytes.into_boxed_slice()),
                    provenance: Provenance::Fixture,
                    verification: Verification::Unchecked,
                }),
                None => Err(StoreError::NotFound { id, origin: "fake" }),
            }
        })
    }

    fn probe(&self, _id: AssetId) -> Presence {
        Presence::Unknown
    }

    /// Answers every id: `fetch_many` promises exactly one [`Completion`] per id, and a
    /// fixture that sent none would hide what a prefetch does.
    fn fetch_many(&self, ids: Vec<AssetId>, out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            for id in ids {
                let req = FetchRequest::one_off(id);
                let result = self.fetch(req).await;
                if out
                    .send(Completion {
                        id,
                        request: req.request,
                        result,
                    })
                    .is_err()
                {
                    return; // the receiver dropped: the batch is cancelled
                }
            }
        })
    }
}
