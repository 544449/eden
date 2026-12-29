//! Blend inputs, depth rule and band: fixed, binary and layered materials.

use eden_assets::material::GEOMETRY_CHUNK_ID;
use eden_assets::model::{GEOSET_COUNT_OFFSET, TEXTURE_TABLE_CHUNK_ID};

use super::fixtures::{
    FakeSource, FixtureLayer, OpFixtureLayer, TRIANGLE, ffna, geometry_chunk_with_materials,
    geometry_chunk_with_op_materials, geoset_record_for_material, texture_table,
};
use super::texture_mapping::{BASE_TEXTURE_TABLE, MAPPING_FILE_ID};

/// The raw array-4 byte `ARRAY4_TABLE` maps to op `1`, the cut-out
/// (`GEQUAL 0x80`).
const RAW_CUTOUT: u8 = 8;

/// The raw array-4 byte `ARRAY4_TABLE` maps to op `7`, a blended op
/// (`GEQUAL 0x01`).
const RAW_BLENDED: u8 = 4;

/// The raw array-4 byte that maps to op `0`, the client's no-blend sentinel.
const RAW_OPAQUE: u8 = 0;

/// The disk array-1 bit that decodes to `TexFlags::SHARP_CUTOUT`.
const TEX_FLAGS_SHARP_CUTOUT: u16 = 0x0020;

/// The blend cases: one material per row, its layers as
/// `(raw array-4 byte, raw array-1 flags)`, and the `BlendInputs` a geoset
/// naming it must come back with.
///
/// **Every row is multi-layer and every row's layers disagree**, because
/// in a single-layer row layer 0 IS the last layer and the row cannot tell
/// the selectors apart.
const BLEND_CASES: [(&[(u8, u16)], Option<u32>, bool, &str); 6] = [
    (
        &[(RAW_CUTOUT, 0), (RAW_BLENDED, 0)],
        Some(1),
        false,
        "layer 0 cuts out and the last layer blends: op 1, not 7",
    ),
    (
        &[(RAW_BLENDED, 0), (RAW_CUTOUT, 0)],
        Some(7),
        false,
        "the mirror row, so neither op wins by value",
    ),
    (
        &[(RAW_OPAQUE, 0), (RAW_CUTOUT, 0)],
        Some(0),
        false,
        "layer 0 is the no-blend sentinel: Some(0), and NOT the first \
         non-zero op further down",
    ),
    (
        &[(RAW_CUTOUT, 0), (RAW_OPAQUE, 0), (RAW_BLENDED, 0)],
        Some(1),
        false,
        "three layers, three ops: layer 0, not the middle and not the last",
    ),
    (
        &[(RAW_CUTOUT, TEX_FLAGS_SHARP_CUTOUT), (RAW_CUTOUT, 0)],
        Some(1),
        true,
        "the sharp-cutout flag is layer 0's",
    ),
    (
        &[(RAW_CUTOUT, 0), (RAW_CUTOUT, TEX_FLAGS_SHARP_CUTOUT)],
        Some(1),
        false,
        "and a later layer's sharp-cutout flag is not, nor is it OR-ed \
         across the material",
    ),
];

/// **THE BLEND INPUTS COME FROM LAYER 0, ASSERTED ON MULTI-LAYER MATERIALS.**
///
///
/// Fails on a selector taking the last layer (rows 1, 2, 4 and 6), the first
/// non-zero op (row 3), any fixed middle layer (row 4), or OR-ing
/// `SHARP_CUTOUT` across the material (row 6); and an `ARRAY4_TABLE` lookup
/// dropped, since the rows' raw bytes and expected ops are never equal.
#[test]
fn each_geoset_takes_its_blend_inputs_from_material_layer_0() {
    let materials: Vec<Vec<OpFixtureLayer>> = BLEND_CASES
        .iter()
        .map(|(layers, _, _, _)| {
            layers
                .iter()
                .map(|&(raw_op, tex_flags)| ((0, 0, tex_flags), raw_op))
                .collect()
        })
        .collect();
    let geosets: Vec<Vec<u8>> = (0..materials.len())
        .map(|index| {
            geoset_record_for_material(u16::try_from(index).expect("six materials"), &TRIANGLE)
        })
        .collect();
    let file = ffna(&[
        (TEXTURE_TABLE_CHUNK_ID, texture_table(&[Some(4_001)])),
        (
            GEOMETRY_CHUNK_ID,
            geometry_chunk_with_op_materials(&materials, &geosets),
        ),
    ]);
    let source = FakeSource::default().with(MAPPING_FILE_ID, file);

    let mut parts = Vec::new();
    let decoded = super::super::load_model_parts(&source, MAPPING_FILE_ID, None, &mut parts)
        .expect("the fixture model decodes");
    assert_eq!(
        decoded,
        BLEND_CASES.len(),
        "one geoset per case, or the cases and the answers are misaligned"
    );

    for (index, (layers, op, sharp_cutout, why)) in BLEND_CASES.iter().enumerate() {
        assert_eq!(
            (parts[index].blend.op, parts[index].blend.sharp_cutout),
            (*op, *sharp_cutout),
            "material {index} with layers {layers:?}: {why}"
        );
    }
}

/// A `0x0FA0` chunk with BOTH dialects: `layered` materials first, then
/// `binary` ones, each binary material a slice of `(texture index, raw
/// combine byte)` layers. Op selector 1, so both dialects carry their op
/// arrays. Every binary material owns one texture-table entry (byte 7) and
/// no UV animations (byte 8).
fn geometry_chunk_with_binary(
    layered: &[&[FixtureLayer]],
    binary: &[&[(u8, u8)]],
    geosets: &[Vec<u8>],
) -> Vec<u8> {
    let mut out = geometry_chunk_with_materials(layered, &[]);
    let binary_layers: usize = binary.iter().map(|m| m.len()).sum();
    out[0x19] = u8::try_from(binary.len()).expect("few binary materials");
    out[0x1A..0x1C].copy_from_slice(&u16::try_from(binary.len()).expect("few").to_le_bytes());
    out[0x1D] = u8::try_from(binary_layers).expect("few binary layers");
    let count = geosets.len() as u32;
    out[GEOSET_COUNT_OFFSET..GEOSET_COUNT_OFFSET + 4].copy_from_slice(&count.to_le_bytes());
    for (position, layers) in binary.iter().enumerate() {
        // flags, BYTE 1 = the material's own position as its `.amat`
        // index, unread word, BYTE 6 = layers, byte 7 = one texture entry,
        // byte 8 = no UV animations.
        let n = u8::try_from(layers.len()).expect("few layers");
        let amat = u8::try_from(position).expect("few materials");
        out.extend_from_slice(&[0, amat, 0, 0, 0, 0, n, 1, 0]);
    }
    out.extend(std::iter::repeat_n(0u8, binary_layers * 2)); // flags
    for layers in binary {
        out.extend(layers.iter().map(|(texture, _)| *texture));
    }
    for layers in binary {
        out.extend(layers.iter().map(|(_, combine)| *combine));
    }
    out.extend(std::iter::repeat_n(0u8, binary.len() * 8)); // two u32 arrays
    for _ in binary {
        out.extend_from_slice(b"m\0");
    }
    for geoset in geosets {
        out.extend_from_slice(geoset);
    }
    out
}

/// **A BINARY MATERIAL TAKES ITS OWN LAYER RUN, AT ITS COMBINED INDEX.**
///
/// Record byte 6 is a binary material's layer range
/// (`BinaryMaterials::layers_of`), and a geoset's material index runs over
/// layered-then-binary.
///
/// Fails on: Binary materials ignored (rows 2 and 3 `None`);
/// the combined index not offset by the layered count (row 2 reads binary
/// material 1 and answers 60000); the layer start not accumulated (row 3 reads
/// material 0's layers and answers 4003); the atlas slot walk left layered-only
/// (row 3's slot `None`).
#[test]
fn a_binary_material_takes_its_own_layer_run_at_its_combined_index() {
    let layered: &[FixtureLayer] = &[(0, 0, 0)];
    // Binary material 0 (combined 1): textures 2 then 0.
    // Binary material 1 (combined 2): texture 3, combine byte 2 = armour.
    let binary: [&[(u8, u8)]; 2] = [&[(2, 0), (0, 0)], &[(3, 2)]];
    let geosets: Vec<Vec<u8>> = (0..3)
        .map(|index| geoset_record_for_material(index, &TRIANGLE))
        .collect();
    let file = ffna(&[
        (TEXTURE_TABLE_CHUNK_ID, texture_table(&BASE_TEXTURE_TABLE)),
        (
            GEOMETRY_CHUNK_ID,
            geometry_chunk_with_binary(&[layered], &binary, &geosets),
        ),
    ]);
    let source = FakeSource::default().with(MAPPING_FILE_ID, file);

    let mut parts = Vec::new();
    let decoded = super::super::load_model_parts(&source, MAPPING_FILE_ID, None, &mut parts)
        .expect("the mixed-dialect model decodes");
    assert_eq!(decoded, 3);

    let got: Vec<(Option<u32>, Option<usize>)> = parts
        .iter()
        .map(|p| (p.base_texture, p.atlas_slot))
        .collect();
    assert_eq!(
        got,
        vec![
            (Some(4_001), None),     // layered material 0
            (Some(4_003), None),     // binary 0: ITS layer 0 is texture 2
            (Some(60_000), Some(1)), // binary 1: its own run, armour slot
        ]
    );
    // Binary ops live in the .amat file, and none is served here: unread.
    assert_eq!(parts[1].blend.op, None);
}

/// A layered material of the given record byte 0 and sort byte, and its
/// layers as `(raw array-4 byte, raw disk texflags)`.
pub(super) fn layered(
    b0: u8,
    sort: u8,
    layers: &[(u8, u16)],
) -> (
    eden_assets::material::layered::LayeredMaterial,
    Vec<eden_assets::material::layered::LayeredLayer>,
) {
    use eden_assets::material::types::{
        CombineOp, PixelShaderId, RawOpCode, SortBand, TexCoordSource, TextureIndex,
    };
    use eden_assets::material::{MaterialFlags, TexFlags};
    let material = eden_assets::material::layered::LayeredMaterial {
        flags: MaterialFlags::decode(b0),
        sort_band: SortBand::resolve(sort),
        sort_raw: sort,
        unknown_word: 0,
        pixel_shader: PixelShaderId::new(0).expect("shader 0"),
        layer_start: 0,
        layer_count: u8::try_from(layers.len()).expect("few"),
    };
    let layers = layers
        .iter()
        .map(
            |&(op, flags)| eden_assets::material::layered::LayeredLayer {
                tex_flags: TexFlags::decode(flags),
                tex_coord: TexCoordSource::decode(0).expect("UV set 0"),
                tex_transform: 0,
                raw_op: RawOpCode::decode(op),
                texture: TextureIndex::decode(0),
                combine: CombineOp::DEFAULT,
            },
        )
        .collect();
    (material, layers)
}

/// **The client's depth rule and band for a layered material**, row by row.
///
/// Raw array-4 bytes through `ARRAY4_TABLE`: 8 -> op 1, 1 -> 3, 4 -> 7,
/// 6 -> 13. Disk texflag `0x20` is runtime `0x40000` (`SHARP_CUTOUT`).
/// Record byte 0 `2` sets material flag `0x20000`. Sort bytes through
/// `SORT_TABLE`: 2 -> 2, 8 -> 11, 10 -> 15, 1 -> 1.
///
/// Fails on the transparent bit ignoring the last op (row 8 blends), the
/// layer-flag test (row 6), the mixed-op exemption (rows 1/4 stop writing
/// depth), the material-flag mask (row 2 keeps writing); the band not resolving
/// 0 by transparency (rows 1/3), not clamping (rows 9/10). Record byte 0 `8`
/// sets material flag `0x40`, which becomes shader flag `0x100`: no depth
/// write, whatever the ops (rows 13/14).
#[test]
fn the_layered_depth_rule_and_band_follow_the_client() {
    // (b0, sort, layers, band, depth_write, why)
    let rows: [(u8, u8, &[(u8, u16)], u8, bool, &str); 14] = [
        (
            0,
            0,
            &[(4, 0)],
            11,
            true,
            "op 7: translucent, mixed-op, writes",
        ),
        (
            2,
            0,
            &[(4, 0)],
            11,
            false,
            "and material flag 0x20000 stops the write",
        ),
        (
            0,
            0,
            &[(1, 0)],
            11,
            false,
            "op 3 alone: translucent, not mixed",
        ),
        (
            0,
            0,
            &[(1, 0), (6, 0)],
            11,
            true,
            "op 3 then 13: a later op differs",
        ),
        (0, 0, &[(8, 0)], 2, true, "op 1, the cut-out: opaque"),
        (
            0,
            0,
            &[(4, 0x20)],
            2,
            true,
            "every layer SHARP_CUTOUT: opaque",
        ),
        (
            0,
            0,
            &[(4, 0x20), (4, 0)],
            11,
            true,
            "one layer without it: translucent",
        ),
        (0, 0, &[(4, 0), (8, 0)], 2, true, "last op 1: opaque"),
        (
            0,
            2,
            &[(1, 0)],
            11,
            false,
            "translucent authored 2: clamped to 11",
        ),
        (0, 8, &[(8, 0)], 2, true, "opaque authored 11: clamped to 2"),
        (0, 10, &[(1, 0)], 15, false, "translucent authored 15 kept"),
        (0, 1, &[(8, 0)], 1, true, "opaque authored 1 kept"),
        (
            8,
            0,
            &[(4, 0)],
            11,
            false,
            "material flag 0x40 stops a mixed-op write",
        ),
        (8, 0, &[(8, 0)], 2, false, "and an opaque one's"),
    ];
    for (b0, sort, layers, band, write, why) in rows {
        let (material, layers) = layered(b0, sort, layers);
        assert_eq!(
            super::super::material::layered_draw_order(&material, &layers),
            (band, write),
            "{why}"
        );
    }
}

/// An `.amat` file: an optional `GRMT` `(band selector, flag word)`, then
/// `GRSN` with the given raw ops, or `DX9S` only.
fn amat_file_with(grmt: Option<(u8, u16)>, raw_ops: Option<&[u32]>) -> Vec<u8> {
    let mut out = b"AMAT".to_vec();
    out.extend_from_slice(&4u32.to_le_bytes());
    if let Some((band, flags)) = grmt {
        let mut payload = vec![1, 1, 0, band];
        payload.extend_from_slice(&flags.to_le_bytes());
        payload.resize(24, 0);
        out.extend_from_slice(b"GRMT");
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&payload);
    }
    if let Some(ops) = raw_ops {
        let mut payload = (ops.len() as u32).to_le_bytes().to_vec();
        payload.extend_from_slice(&4u32.to_le_bytes()); // ops right after
        for op in ops {
            payload.extend_from_slice(&op.to_le_bytes());
        }
        out.extend_from_slice(b"GRSN");
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&payload);
    }
    out.extend_from_slice(b"DX9S");
    out.extend_from_slice(&0u32.to_le_bytes());
    out
}

/// **A BINARY MATERIAL'S OP IS ITS `.amat` FILE'S FIRST TEXTURE OP.**
///
/// Byte 1 indexes the model's `0x0FAD` table, the entry is an
/// `.amat` file id, and `GRSN`'s raw ops go through `GRSN_OP_TABLE`.
///
/// Fails on the `.amat` not fetched or `0x0FAD` not read (row 2 `None`); the
/// remap skipped (raw 6 would stay 6, not 7); byte 1 ignored so every material
/// reads entry 0 (row 3 `Some(7)`); the binary index not offset by the layered
/// count (row 2 reads material 1).
#[test]
fn a_binary_materials_op_comes_from_its_amat_file() {
    const AMAT_GRSN: u32 = 4_101;
    const AMAT_DX9S: u32 = 4_102;
    let layered: &[FixtureLayer] = &[(0, 0, 0)];
    let binary: [&[(u8, u8)]; 2] = [&[(0, 0)], &[(0, 0)]];
    let geosets: Vec<Vec<u8>> = (0..3)
        .map(|index| geoset_record_for_material(index, &TRIANGLE))
        .collect();
    let file = ffna(&[
        (TEXTURE_TABLE_CHUNK_ID, texture_table(&BASE_TEXTURE_TABLE)),
        (
            GEOMETRY_CHUNK_ID,
            geometry_chunk_with_binary(&[layered], &binary, &geosets),
        ),
        (
            super::super::model::AMAT_TABLE_CHUNK_ID,
            texture_table(&[Some(AMAT_GRSN), Some(AMAT_DX9S)]),
        ),
    ]);
    // The op-7 file is a transparent shader (GRMT 0x80) in selector 8,
    // band 11; the DX9S-only one carries a GRMT too, selector 4, band 7.
    let source = FakeSource::default()
        .with(MAPPING_FILE_ID, file)
        .with(AMAT_GRSN, amat_file_with(Some((8, 0x80)), Some(&[6, 1])))
        .with(AMAT_DX9S, amat_file_with(Some((4, 0)), None));

    let mut parts = Vec::new();
    super::super::load_model_parts(&source, MAPPING_FILE_ID, None, &mut parts)
        .expect("the model decodes");
    let ops: Vec<Option<u32>> = parts.iter().map(|p| p.blend.op).collect();
    // Layered: array 4 raw 0 -> op 0. Binary 0: raw 6 -> op 7. Binary 1:
    // DX9S only, so unread.
    assert_eq!(ops, vec![Some(0), Some(7), None]);
    // Band and depth from GRMT (`binary_draw_order`): the transparent
    // shader stops writing; the DX9S-only file is band 7 and writes.
    let state: Vec<(u8, bool)> = parts
        .iter()
        .map(|p| (p.blend.band, p.blend.depth_write_off))
        .collect();
    assert_eq!(state, vec![(2, false), (11, true), (7, false)]);
    assert!(parts.iter().all(|p| !p.blend.sharp_cutout));
}

/// **A binary material's band and depth write follow `GRMT` and the
/// material flags**.
///
/// Fails on: Band 2 forced (rows 1/2/7); the transparent bit ignored (row 2
/// writes); the `0x100` escape ignored (row 3 stops); the `0xE0000` mask on the
/// escape ignored (row 4 writes); `mf 0x40` not mapped to `sf 0x100` (row 5
/// writes); a refused `GRMT` (range 9) trusted (row 6 band 11); no GRMT not
/// band 2 (row 7).
#[test]
fn the_binary_band_and_depth_rule_follow_the_grmt() {
    use eden_assets::material::amat::Grmt;
    let grmt = |sort_selector, flags| {
        Some(Grmt {
            sort_selector,
            flags,
            ..Grmt::default()
        })
    };
    let refused = Some(Grmt {
        tex_array_range: 9,
        sort_selector: 8,
        flags: 0x80,
        ..Grmt::default()
    });
    // (grmt, mf, (band, depth_write), why)
    let rows = [
        (
            grmt(4, 0),
            0,
            (7, true),
            "opaque shader, selector 4: band 7, writes",
        ),
        (
            grmt(8, 0x80),
            0,
            (11, false),
            "transparent shader: no write",
        ),
        (
            grmt(8, 0x180),
            0,
            (11, true),
            "transparent + 0x100 escape: writes",
        ),
        (
            grmt(8, 0x180),
            0x2_0000,
            (11, false),
            "escape masked by mf 0x20000",
        ),
        (
            grmt(1, 0),
            0x40,
            (2, false),
            "mf 0x40 -> sf 0x100: no write",
        ),
        (refused, 0, (2, true), "refused GRMT: band 2, nothing added"),
        (None, 0, (2, true), "no GRMT: band 2"),
    ];
    for (grmt, mf, want, why) in rows {
        assert_eq!(
            super::super::material::binary_draw_order(grmt, mf),
            want,
            "{why}"
        );
    }
}
