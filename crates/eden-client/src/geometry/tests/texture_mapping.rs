//! Which atlas slot and base texture each geoset takes from its material's layers.

use eden_assets::material::GEOMETRY_CHUNK_ID;
use eden_assets::model::TEXTURE_TABLE_CHUNK_ID;

use super::fixtures::{
    FakeSource, FixtureLayer, TEX_FLAGS_BOUND_EXEMPT, TRIANGLE, ffna,
    geometry_chunk_with_materials, geoset_record_for_material, texture_table,
};

/// The `.dat` file id the atlas-mapping fixture is served under.
pub(super) const MAPPING_FILE_ID: u32 = 7_777;

/// The mapping cases: one material per row, its **raw array-6 op bytes**,
/// and the composite slot index a geoset naming it must come back with.
///
/// The disk byte is a `+1`-biased encoding of the slot, so the two are never equal in any row
/// that resolves: a row where they agreed would pass with the bias dropped.
const MAPPING_CASES: [(&[FixtureLayer], Option<usize>, &str); 7] = [
    (
        &[(1, 0, 0)],
        Some(0),
        "disk 1 is slot 0, the SKIN atlas -- not slot 1",
    ),
    (&[(2, 0, 0)], Some(1), "disk 2 is slot 1, the ARMOUR atlas"),
    (&[(3, 0, 0)], Some(2), "disk 3 is slot 2, the EMBLEM atlas"),
    (
        &[(0, 0, 0)],
        None,
        "disk 0 is the sentinel COMBINE_DEFAULT -- 'no blit texture', and \
         NOT slot 0. Reading it as slot 0 draws hair and eyes wearing skin, \
         and shows on no prop because their blit texture 0 is null",
    ),
    (
        &[(4, 0, 0)],
        None,
        "disk 4 is slot 3, which is expressible on disk and which the \
         compositor never writes -- is_composited is what excludes it",
    ),
    (
        &[(4, 0, 0), (2, 0, 0)],
        Some(1),
        "the first COMPOSITED layer wins, not the first layer: slot 3 then \
         the armour atlas",
    ),
    (
        &[(7, 0, 0)],
        None,
        "past the table: the client's own `>= 7` fold to COMBINE_DEFAULT",
    ),
];

/// The atlas mapping, asserted per material layer, on bytes: a wrong mapping draws every part
/// correctly placed and wearing the wrong texels, which no geometry check can see.
///
/// Fails on a dropped `+1` bias, the sentinel read as slot 0, `is_composited` skipped, the
/// first layer taken instead of the first composited one, or a mapping per sub-model.
#[test]
fn each_geoset_takes_the_atlas_slot_its_own_material_layer_names() {
    let materials: Vec<&[FixtureLayer]> = MAPPING_CASES.iter().map(|(ops, _, _)| *ops).collect();
    let geosets: Vec<Vec<u8>> = (0..materials.len())
        .map(|index| {
            geoset_record_for_material(u16::try_from(index).expect("seven materials"), &TRIANGLE)
        })
        .collect();
    // A string table of one entry, because the layered dialect bounds every
    // layer's texture index against it and the fixture uses index 0.
    let file = ffna(&[
        (TEXTURE_TABLE_CHUNK_ID, 1u32.to_le_bytes().to_vec()),
        (
            GEOMETRY_CHUNK_ID,
            geometry_chunk_with_materials(&materials, &geosets),
        ),
    ]);
    let source = FakeSource::default().with(MAPPING_FILE_ID, file);

    let mut parts = Vec::new();
    let decoded = super::super::load_model_parts(&source, MAPPING_FILE_ID, None, &mut parts)
        .expect("the fixture model decodes");
    assert_eq!(
        decoded,
        MAPPING_CASES.len(),
        "one geoset per case, or the cases and the answers are misaligned"
    );

    for (index, (ops, expected, why)) in MAPPING_CASES.iter().enumerate() {
        assert_eq!(
            parts[index].atlas_slot, *expected,
            "material {index} with array-6 bytes {ops:?}: {why}"
        );
    }
}

/// The base-texture cases: one material per row, its layers as
/// `(combine op, texture index)`, and the `.dat` file id a geoset naming it
/// must come back with.
///
/// They are read against [`BASE_TEXTURE_TABLE`], whose entry at index `i`
/// is deliberately **not** `i` and whose ids are far apart, so a row that
/// returned an index instead of an id, or the wrong entry, cannot pass.
const BASE_TEXTURE_CASES: [(&[FixtureLayer], Option<u32>, &str); 6] = [
    (
        &[(0, 0, 0)],
        Some(4_001),
        "entry 0, and the answer is the ID the entry ENCODES -- not the \
         index, and not the encoded n0",
    ),
    (
        &[(0, 2, 0)],
        Some(4_003),
        "entry 2: an off-by-one in the walk lands on 4001 or on the empty \
         entry, and both are visibly wrong",
    ),
    (
        &[(0, 1, 0)],
        None,
        "entry 1 is the EMPTY string -- a hole in the table, which the \
         client's base texture 1 holds as null. It must hold its slot: a walk \
         that skipped it would make entry 2 answer here",
    ),
    (
        &[(0, 9, TEX_FLAGS_BOUND_EXEMPT)],
        None,
        "index 9 is past the table's count: the client's own white-texture \
         case, not an error. It needs TEXTURE_BOUND_EXEMPT to exist at all, \
         because MaterialSection::parse refuses the whole section otherwise \
         -- which is why retail has zero such layers",
    ),
    (
        &[(0, 2, 0), (0, 0, 0)],
        Some(4_003),
        "LAYER 0, not the first layer that resolves: taking layer 1 here \
         would promote a detail overlay to the base image, and an overlay \
         drawn as a base image IS wrong texels",
    ),
    (
        &[(0, 1, 0), (0, 0, 0)],
        None,
        "layer 0 is empty and layer 1 is not: still None. This is the row \
         that separates 'layer 0' from 'the first layer that names a \
         texture', and only this row does",
    ),
];

/// The table [`BASE_TEXTURE_CASES`] reads against.
///
/// Index 1 is the empty entry. The ids are neither consecutive nor equal to
/// their indices, so an answer that is an index, an offset or a neighbour
/// is distinguishable from the right one.
pub(super) const BASE_TEXTURE_TABLE: [Option<u32>; 4] =
    [Some(4_001), None, Some(4_003), Some(60_000)];

/// The base-texture mapping, per material and its layer 0, against literals this module wrote.
///
/// Fails on reading the `0x0FAD` table instead, skipping the empty entry, returning the index
/// or the raw `n0` code unit, taking the first resolving layer rather than layer 0, or
/// dropping the table's bound test.
#[test]
fn each_geoset_takes_the_base_texture_its_material_layer_0_names() {
    let materials: Vec<&[FixtureLayer]> = BASE_TEXTURE_CASES
        .iter()
        .map(|(layers, _, _)| *layers)
        .collect();
    let geosets: Vec<Vec<u8>> = (0..materials.len())
        .map(|index| {
            geoset_record_for_material(u16::try_from(index).expect("six materials"), &TRIANGLE)
        })
        .collect();
    // The DECLARED count the material section bounds every layer's texture
    // index against is this table's own length. Row 4's index of 9 is inside
    // the seven-bit field and outside the table, which is the case it exists
    // for.
    let table = texture_table(&BASE_TEXTURE_TABLE);
    let file = ffna(&[
        (TEXTURE_TABLE_CHUNK_ID, table),
        (
            GEOMETRY_CHUNK_ID,
            geometry_chunk_with_materials(&materials, &geosets),
        ),
    ]);
    let source = FakeSource::default().with(MAPPING_FILE_ID, file);

    let mut parts = Vec::new();
    let decoded = super::super::load_model_parts(&source, MAPPING_FILE_ID, None, &mut parts)
        .expect("the fixture model decodes");
    assert_eq!(
        decoded,
        BASE_TEXTURE_CASES.len(),
        "one geoset per case, or the cases and the answers are misaligned"
    );

    for (index, (layers, expected, why)) in BASE_TEXTURE_CASES.iter().enumerate() {
        assert_eq!(
            parts[index].base_texture, *expected,
            "material {index} with layers {layers:?}: {why}"
        );
    }

    // Its dye mask: per model, what the first armour layer (disk 2) names.
    // Fails when the bit is not read, or read off a later layer. Texture 1's
    // next entry is a file, texture 0's is none.
    let mask = Some(4_003);
    assert_eq!(BASE_TEXTURE_TABLE[2], mask);
    let masks: [(&[FixtureLayer], Option<u32>, &str); 5] = [
        (&[(0x22, 1, 0)], mask, "the next entry"),
        (&[(2, 1, 0)], None, "no bit, no mask"),
        (&[(0x21, 1, 0), (0, 1, 0)], None, "the skin's own"),
        (&[(2, 1, 0), (0x22, 1, 0)], None, "a later layer's bit"),
        (&[(0x21, 0, 0), (0x22, 1, 0)], mask, "past the skin's"),
    ];
    for (layers, expected, why) in masks {
        let geoset = geoset_record_for_material(0, &[[1.0, 2.0, -3.0], [-4.0, 5.0, 6.0], [0.0; 3]]);
        let chunk = geometry_chunk_with_materials(&[layers], &[geoset]);
        let file = ffna(&[
            (TEXTURE_TABLE_CHUNK_ID, texture_table(&BASE_TEXTURE_TABLE)),
            (GEOMETRY_CHUNK_ID, chunk),
        ]);
        let source = FakeSource::default().with(MAPPING_FILE_ID, file);
        let mut rig = crate::props::animation::ModelRig::default();
        let mut parts = Vec::new();
        super::super::load_model_parts_with(
            &source,
            MAPPING_FILE_ID,
            None,
            &mut parts,
            Some(&mut rig),
        )
        .expect("the fixture decodes");
        assert_eq!(rig.dye_mask, expected, "{layers:?}: {why}");
    }

    // The paired control: the same geometry chunk with and without the `0x0FA5` chunk. Its one
    // layer is bound-exempt, so its material section parses either way.
    let one: &[FixtureLayer] = &[(0, 0, TEX_FLAGS_BOUND_EXEMPT)];
    let chunk = geometry_chunk_with_materials(&[one], &[geoset_record_for_material(0, &TRIANGLE)]);
    for (table, expected, why) in [
        (
            Some(texture_table(&BASE_TEXTURE_TABLE)),
            Some(4_001),
            "with the table beside it, entry 0 resolves",
        ),
        (
            None,
            None,
            "with no 0x0FA5 chunk there is no table: `None`, and NOT some \
             other chunk's leading bytes read as one",
        ),
    ] {
        let mut records = Vec::new();
        if let Some(table) = table {
            records.push((TEXTURE_TABLE_CHUNK_ID, table));
        }
        records.push((GEOMETRY_CHUNK_ID, chunk.clone()));

        let mut parts = Vec::new();
        let _ = super::super::load_model_parts(
            &FakeSource::default().with(MAPPING_FILE_ID, ffna(&records)),
            MAPPING_FILE_ID,
            None,
            &mut parts,
        )
        .expect("the control model decodes its geometry either way");
        assert_eq!(parts.len(), 1, "one geoset");
        assert_eq!(parts[0].base_texture, expected, "{why}");
    }
}
