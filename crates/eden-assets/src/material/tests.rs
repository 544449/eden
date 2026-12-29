use super::binary::{BinaryMaterials, TextureEntry, UvAnimEntry};
use super::layered::LayeredMaterials;
use super::*;

/// The header fields this module reads, in a shape a test can state
/// without counting padding. [`Header::bytes`] is the only place the
/// offsets appear, so a test asserting a *behaviour* cannot silently
/// depend on a wrong offset.
#[derive(Clone, Copy)]
struct Header {
    version: u32,
    section_flags: u8,
    layered_materials: u8,
    binary_materials: u8,
    binary_textures: u16,
    layered_layers: u8,
    binary_layers: u8,
    binary_uv_anims: u16,
    op_selector: u32,
    lights: u8,
    table_18: u16,
}

impl Default for Header {
    fn default() -> Self {
        Self {
            version: GEOMETRY_VERSION,
            section_flags: 0,
            layered_materials: 0,
            binary_materials: 0,
            binary_textures: 0,
            layered_layers: 0,
            binary_layers: 0,
            binary_uv_anims: 0,
            op_selector: 0,
            lights: 0,
            table_18: 0,
        }
    }
}

impl Header {
    fn bytes(self) -> [u8; MIN_CHUNK_LEN] {
        let mut h = [0u8; MIN_CHUNK_LEN];
        h[0x00..0x04].copy_from_slice(&self.version.to_le_bytes());
        h[0x08] = self.section_flags;
        h[0x18] = self.layered_materials;
        h[0x19] = self.binary_materials;
        h[0x1A..0x1C].copy_from_slice(&self.binary_textures.to_le_bytes());
        h[0x1C] = self.layered_layers;
        h[0x1D] = self.binary_layers;
        h[0x1E..0x20].copy_from_slice(&self.binary_uv_anims.to_le_bytes());
        h[0x20..0x24].copy_from_slice(&self.op_selector.to_le_bytes());
        h[0x30] = self.lights;
        h[0x50..0x52].copy_from_slice(&self.table_18.to_le_bytes());
        h
    }
}

fn chunk(header: Header, body: &[u8]) -> Vec<u8> {
    let mut out = header.bytes().to_vec();
    out.extend_from_slice(body);
    out
}

/// One 8-byte layered material record.
fn layered_material(b0: u8, sort: u8, shader: u8, layers: u8) -> Vec<u8> {
    vec![b0, sort, 0, 0, 0, 0, shader, layers]
}

/// The layered dialect's six parallel per-layer arrays.
fn layered_layer_arrays(
    tex_flags: &[u16],
    tex_coords: &[i8],
    tex_transforms: &[u32],
    array4: &[u8],
    textures: &[u8],
    ops: Option<&[u8]>,
) -> Vec<u8> {
    let mut out = Vec::new();
    for v in tex_flags {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for v in tex_coords {
        out.push(v.to_le_bytes()[0]);
    }
    for v in tex_transforms {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(array4);
    out.extend_from_slice(textures);
    if let Some(ops) = ops {
        out.extend_from_slice(ops);
    }
    out
}

/// One 9-byte binary material record.
fn binary_material(b0: u8, sort: u8, layers: u8, textures: u8, uv_anims: u8) -> Vec<u8> {
    vec![b0, sort, 0, 0, 0, 0, layers, textures, uv_anims]
}

fn u32s(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn names(values: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    for v in values {
        out.extend_from_slice(v.as_bytes());
        out.push(0);
    }
    out
}

#[test]
fn minimum_valid_input_is_the_header_alone() {
    let bytes = chunk(Header::default(), &[]);
    assert_eq!(bytes.len(), MIN_CHUNK_LEN);
    let section = MaterialSection::parse(&bytes, 0).expect("header-only chunk");
    assert_eq!(section.consumed_bytes, MIN_CHUNK_LEN);
    assert_eq!(section.layered, LayeredMaterials::default());
    assert_eq!(section.binary, BinaryMaterials::default());
    assert_eq!(section.contributed_model_flags, 0);
}

#[test]
fn one_byte_short_of_the_header_is_a_named_refusal_not_a_truncation() {
    let bytes = chunk(Header::default(), &[]);
    let err = MaterialSection::parse(&bytes[..MIN_CHUNK_LEN - 1], 0).unwrap_err();
    let expected = u32::try_from(MIN_CHUNK_LEN - 1).expect("fits");
    assert!(
        matches!(err, MaterialError::ShortChunk { available } if available == expected),
        "{err:?}"
    );
}

#[test]
fn a_wrong_version_word_is_rejected_before_any_count_is_read() {
    // A count that would itself be rejected, so a fall-through would
    // surface a different error and this ordering claim would fail.
    let header = Header {
        version: 0x25,
        layered_materials: 0xFF,
        ..Header::default()
    };
    let err = MaterialSection::parse(&chunk(header, &[]), 0).unwrap_err();
    assert!(
        matches!(
            err,
            MaterialError::UnsupportedGeometryVersion { found: 0x25 }
        ),
        "{err:?}"
    );
}

#[test]
fn the_two_header_counts_the_client_rejects_are_rejected() {
    let header = Header {
        layered_materials: 0xFF,
        ..Header::default()
    };
    assert!(matches!(
        MaterialSection::parse(&chunk(header, &[]), 0),
        Err(MaterialError::ReservedLayeredMaterialCount)
    ));
    // 0xFE is the largest accepted, which is what caps the layered
    // material array at 254 rather than 255. With no body it then fails
    // on truncation rather than on the count.
    let header = Header {
        layered_materials: 0xFE,
        ..Header::default()
    };
    assert!(matches!(
        MaterialSection::parse(&chunk(header, &[]), 0),
        Err(MaterialError::Cursor(_))
    ));

    let header = Header {
        layered_layers: 0x80,
        ..Header::default()
    };
    assert!(matches!(
        MaterialSection::parse(&chunk(header, &[]), 0),
        Err(MaterialError::LayeredLayerCountTooLarge { count: 0x80 })
    ));
    // 0x7F is accepted, and with no materials nothing reads those layers.
    let header = Header {
        layered_layers: 0x7F,
        ..Header::default()
    };
    assert!(MaterialSection::parse(&chunk(header, &[]), 0).is_ok());
}

#[test]
fn the_op_selector_accepts_the_range_the_client_accepts() {
    for selector in 0..=7u32 {
        let header = Header {
            op_selector: selector,
            ..Header::default()
        };
        let section = MaterialSection::parse(&chunk(header, &[]), 0)
            .unwrap_or_else(|e| panic!("selector {selector} must be accepted: {e:?}"));
        assert_eq!(section.header.op_selector.get(), selector);
        assert_eq!(section.header.op_selector.has_op_bytes(), selector != 0);
    }
    let header = Header {
        op_selector: 8,
        ..Header::default()
    };
    assert!(matches!(
        MaterialSection::parse(&chunk(header, &[]), 0),
        Err(MaterialError::InvalidOpSelector { selector: 8 })
    ));
}

/// The two counts below are header fields whose sections sit before the
/// materials, so the materials do not begin at `+0x54`. A parser that starts
/// there decodes a material
/// record out of the middle of the `0x1C`-stride table.
#[test]
fn two_tables_sit_between_the_header_and_the_materials() {
    // One 0x1C-stride record, and one variable record whose tail is
    // 2*7 + (1+1+1)*8 = 38 bytes on top of its 0x18-byte head.
    let mut variable = vec![0u8; 0x18];
    variable[0x08..0x0C].copy_from_slice(&2u32.to_le_bytes());
    variable[0x0C..0x10].copy_from_slice(&1u32.to_le_bytes());
    variable[0x10..0x14].copy_from_slice(&1u32.to_le_bytes());
    variable[0x14..0x18].copy_from_slice(&1u32.to_le_bytes());
    let variable_tail = 2 * 7 + (1 + 1 + 1) * 8;

    let mut body = vec![0u8; LIGHT_RECORD_LEN];
    body.extend_from_slice(&variable);
    body.extend_from_slice(&vec![0u8; variable_tail]);
    let materials_at = MIN_CHUNK_LEN + body.len();

    // A layered material whose sort byte is distinctive, so landing on
    // the wrong offset resolves a different band.
    body.extend_from_slice(&layered_material(0, 10, 0, 0));

    let header = Header {
        layered_materials: 1,
        lights: 1,
        table_18: 1,
        ..Header::default()
    };
    let section = MaterialSection::parse(&chunk(header, &body), 0).expect("parses");
    assert_eq!(section.consumed_bytes, materials_at + 8);
    let material = section.layered.materials.first().expect("one material");
    assert_eq!(material.sort_raw, 10);
    assert_eq!(material.sort_band.map(SortBand::get), Some(15));
}

#[test]
fn layered_layer_counts_must_sum_to_the_header_declaration() {
    let mut body = layered_material(0, 0, 0, 2);
    body.extend_from_slice(&layered_layer_arrays(
        &[0, 0],
        &[0, 0],
        &[0, 0],
        &[0, 0],
        &[0, 0],
        None,
    ));
    let ok = Header {
        layered_materials: 1,
        layered_layers: 2,
        ..Header::default()
    };
    assert!(MaterialSection::parse(&chunk(ok, &body), 1).is_ok());

    // Declaring *fewer* layers than the records claim reaches the sum
    // check. Declaring more does not: the client's span precheck
    // (`section_len`) runs first and fails on the bytes, which is the
    // client's own order and is checked below.
    let bad = Header {
        layered_layers: 1,
        ..ok
    };
    let err = MaterialSection::parse(&chunk(bad, &body), 1).unwrap_err();
    assert!(
        matches!(
            err,
            MaterialError::LayerCountMismatch {
                summed: 2,
                declared: 1
            }
        ),
        "{err:?}"
    );

    let over = Header {
        layered_layers: 3,
        ..ok
    };
    let err = MaterialSection::parse(&chunk(over, &body), 1).unwrap_err();
    assert!(matches!(err, MaterialError::Cursor(_)), "{err:?}");
}

#[test]
fn pixel_shader_eight_is_refused_by_name() {
    let header = Header {
        layered_materials: 1,
        ..Header::default()
    };
    let body = layered_material(0, 0, 8, 0);
    assert!(matches!(
        MaterialSection::parse(&chunk(header, &body), 0),
        Err(MaterialError::ReservedPixelShader { index: 0 })
    ));
    // Every other id is accepted; 8 is the only reserved one.
    let body = layered_material(0, 0, 7, 0);
    assert!(MaterialSection::parse(&chunk(header, &body), 0).is_ok());
    let body = layered_material(0, 0, 9, 0);
    assert!(MaterialSection::parse(&chunk(header, &body), 0).is_ok());
}

#[test]
fn a_texcoord_below_minus_three_is_refused() {
    let header = Header {
        layered_materials: 1,
        layered_layers: 1,
        ..Header::default()
    };
    for (raw, ok) in [(-3i8, true), (-4, false), (i8::MIN, false)] {
        let mut body = layered_material(0, 0, 0, 1);
        body.extend_from_slice(&layered_layer_arrays(
            // TRANSFORM, so the texgen invariant does not fire instead.
            &[0x0040],
            &[raw],
            &[0],
            &[0],
            &[0],
            None,
        ));
        let got = MaterialSection::parse(&chunk(header, &body), 1);
        assert_eq!(got.is_ok(), ok, "raw {raw}: {got:?}");
        if !ok {
            assert!(matches!(
                got,
                Err(MaterialError::TexCoordOutOfDomain { layer: 0, .. })
            ));
        }
    }
}

#[test]
fn a_texture_index_past_the_string_table_is_refused_unless_the_layer_is_exempt() {
    let header = Header {
        layered_materials: 1,
        layered_layers: 1,
        ..Header::default()
    };
    let build = |tex_flags: u16, texture: u8| {
        let mut body = layered_material(0, 0, 0, 1);
        body.extend_from_slice(&layered_layer_arrays(
            &[tex_flags],
            &[0],
            &[0],
            &[0],
            &[texture],
            None,
        ));
        chunk(header, &body)
    };

    // A table of two names: index 1 is in range, index 2 is not.
    assert!(MaterialSection::parse(&build(0, 1), 2).is_ok());
    let err = MaterialSection::parse(&build(0, 2), 2).unwrap_err();
    assert!(
        matches!(
            err,
            MaterialError::TextureIndexOutOfRange {
                layer: 0,
                index: 2,
                count: 2
            }
        ),
        "{err:?}"
    );
    // Disk bit 4 decodes to TEXTURE_BOUND_EXEMPT and lifts the bound.
    assert!(MaterialSection::parse(&build(0x0010, 2), 2).is_ok());
    // The texture byte's flag bit is masked off before the check, so 0x82
    // is index 2 and fails identically.
    assert!(MaterialSection::parse(&build(0, 0x82), 2).is_err());
    // A zero-entry string table rejects every non-exempt layer.
    assert!(MaterialSection::parse(&build(0, 0), 0).is_err());
}

#[test]
fn a_generated_texcoord_without_transform_must_carry_a_zero_texgen_index() {
    let header = Header {
        layered_materials: 1,
        layered_layers: 1,
        ..Header::default()
    };
    let build = |tex_flags: u16, tex_coord: i8, tex_transform: u32| {
        let mut body = layered_material(0, 0, 0, 1);
        body.extend_from_slice(&layered_layer_arrays(
            &[tex_flags],
            &[tex_coord],
            &[tex_transform],
            &[0],
            &[0],
            None,
        ));
        chunk(header, &body)
    };

    // Generated, no TRANSFORM, zero index: accepted, and sets model flag 8.
    let section = MaterialSection::parse(&build(0, -1, 0), 1).expect("zero index is legal");
    assert_eq!(section.contributed_model_flags, 0x8);

    // Generated, no TRANSFORM, non-zero index: the client refuses it.
    let err = MaterialSection::parse(&build(0, -1, 7), 1).unwrap_err();
    assert!(
        matches!(
            err,
            MaterialError::TexGenOnGeneratedCoord { layer: 0, index: 7 }
        ),
        "{err:?}"
    );

    // TRANSFORM present: the invariant does not apply and no flag is set.
    let section = MaterialSection::parse(&build(0x0040, -1, 7), 1).expect("transform exempts");
    assert_eq!(section.contributed_model_flags, 0);

    // A mesh UV set is not generated, so neither branch applies.
    let section = MaterialSection::parse(&build(0, 3, 7), 1).expect("uv set");
    assert_eq!(section.contributed_model_flags, 0);
}

#[test]
fn the_op_selector_adds_one_byte_per_layer_in_the_layered_dialect() {
    let mut header = Header {
        layered_materials: 1,
        layered_layers: 1,
        op_selector: 1,
        ..Header::default()
    };
    let mut with_ops = layered_material(0, 0, 0, 1);
    with_ops.extend_from_slice(&layered_layer_arrays(
        &[0x0040],
        &[0],
        &[0],
        &[0],
        &[0x80],
        Some(&[5]),
    ));
    // Every non-zero selector the client accepts takes this branch, and
    // takes it identically: the byte is present and decoded the same way.
    // Retail authors 2 and 3 as well as 1, so this is not a hypothetical
    // range — see `tests/real_material_selector.rs`.
    for selector in 1..=OpSelector::MAX {
        header.op_selector = selector;
        let section = MaterialSection::parse(&chunk(header, &with_ops), 1).expect("with ops");
        assert_eq!(section.consumed_bytes, MIN_CHUNK_LEN + 8 + 9 + 1);
        // Op byte 5 with the texture byte's 0x80 set maps through the
        // table to 4 rather than being folded to the default.
        let layer = section.layered.layers.first().expect("one layer");
        assert_eq!(
            layer.combine,
            CombineOp {
                value: 4,
                high_bit: false
            }
        );
    }

    // Selector 0: the array is absent and every layer takes the default.
    let header = Header {
        op_selector: 0,
        ..header
    };
    let mut without_ops = layered_material(0, 0, 0, 1);
    without_ops.extend_from_slice(&layered_layer_arrays(
        &[0x0040],
        &[0],
        &[0],
        &[0],
        &[0x80],
        None,
    ));
    let section = MaterialSection::parse(&chunk(header, &without_ops), 1).expect("no ops");
    assert_eq!(section.consumed_bytes, MIN_CHUNK_LEN + 8 + 9);
    assert_eq!(
        section.layered.layers.first().map(|l| l.combine),
        Some(CombineOp::DEFAULT)
    );
}

#[test]
fn binary_texture_ranges_must_tile_the_declared_table() {
    let mut body = binary_material(0, 0, 0, 1, 0);
    body.extend_from_slice(&binary_material(0, 0, 0, 1, 0));
    body.extend_from_slice(&u32s(&[10, 20]));
    body.extend_from_slice(&u32s(&[30, 40]));
    body.extend_from_slice(&names(&["a.atex", "b.atex"]));

    let ok = Header {
        binary_materials: 2,
        binary_textures: 2,
        ..Header::default()
    };
    let section = MaterialSection::parse(&chunk(ok, &body), 0).expect("tiles exactly");
    assert_eq!(section.binary.materials.len(), 2);

    let bad = Header {
        binary_textures: 3,
        ..ok
    };
    let err = MaterialSection::parse(&chunk(bad, &body), 0).unwrap_err();
    assert!(
        matches!(
            err,
            MaterialError::TextureRangeMismatch {
                summed: 2,
                declared: 3
            }
        ),
        "{err:?}"
    );
}

/// Record byte 6 partitions the binary layer array: each material's run
/// starts where the previous one's ended.
///
/// Catches: a `layer_start` not accumulated (both runs start at 0, so the
/// second material reads the first's layers); byte 6 read from the wrong offset
/// (byte 7 is 1 for both, so the runs come back length 1); an overhanging run
/// not clipped.
#[test]
fn binary_byte_6_partitions_the_layer_array() {
    // Material 0 owns two layers, material 1 owns three. Byte 7 (textures)
    // is deliberately 1 for both so a byte-6/byte-7 mix-up shows.
    let mut body = binary_material(0, 0, 2, 1, 0);
    body.extend_from_slice(&binary_material(0, 0, 3, 1, 0));
    // Five layers: flags, then texture bytes 10..=14, no op array.
    body.extend_from_slice(&[0u8; 10]);
    body.extend_from_slice(&[10, 11, 12, 13, 14]);
    body.extend_from_slice(&u32s(&[0, 0]));
    body.extend_from_slice(&u32s(&[0, 0]));
    body.extend_from_slice(&names(&["a", "b"]));

    let header = Header {
        binary_materials: 2,
        binary_layers: 5,
        binary_textures: 2,
        ..Header::default()
    };
    let section = MaterialSection::parse(&chunk(header, &body), 0).expect("parses");
    let runs: Vec<Vec<u8>> = section
        .binary
        .materials
        .iter()
        .map(|m| {
            section
                .binary
                .layers_of(m)
                .iter()
                .map(|l| l.texture.index)
                .collect()
        })
        .collect();
    assert_eq!(runs, vec![vec![10, 11], vec![12, 13, 14]]);

    // A count that overhangs the array is clipped, not a panic or a read
    // of the next section.
    let mut overhang = section.binary.materials[1];
    overhang.layer_count = 9;
    assert_eq!(section.binary.layers_of(&overhang).len(), 3);
    overhang.layer_start = 99;
    assert_eq!(section.binary.layers_of(&overhang), []);
}

/// The binary dialect's `texture_count * 8` bytes are **two parallel `u32`
/// arrays**, not an interleaved 8-byte record. Reading them as fixed-size
/// texture records transposes every pair, which this fixture catches.
#[test]
fn binary_texture_words_are_two_parallel_arrays_not_one_record() {
    let mut body = binary_material(0, 0, 0, 2, 0);
    body.extend_from_slice(&u32s(&[0xAAAA_0000, 0xAAAA_0001]));
    body.extend_from_slice(&u32s(&[0xBBBB_0000, 0xBBBB_0001]));
    body.extend_from_slice(&names(&["first", "second"]));

    let header = Header {
        binary_materials: 1,
        binary_textures: 2,
        ..Header::default()
    };
    let section = MaterialSection::parse(&chunk(header, &body), 0).expect("parses");
    let entries: Vec<TextureEntry> = section.binary.textures.clone();
    assert_eq!(entries.len(), 2);
    assert_eq!(
        (entries[0].unknown_0, entries[0].unknown_1),
        (0xAAAA_0000, 0xBBBB_0000)
    );
    assert_eq!(
        (entries[1].unknown_0, entries[1].unknown_1),
        (0xAAAA_0001, 0xBBBB_0001)
    );
    assert_eq!(section.binary.name_str(&entries[0]), Some("first"));
    assert_eq!(section.binary.name_str(&entries[1]), Some("second"));

    let material = section.binary.materials.first().expect("one material");
    assert_eq!(section.binary.textures_of(material).len(), 2);
    // The whole name table is one allocation and holds no terminators.
    assert_eq!(section.binary.names, b"firstsecond");
}

#[test]
fn an_unterminated_texture_name_is_refused() {
    let mut body = binary_material(0, 0, 0, 1, 0);
    body.extend_from_slice(&u32s(&[0]));
    body.extend_from_slice(&u32s(&[0]));
    body.extend_from_slice(b"no terminator here");

    let header = Header {
        binary_materials: 1,
        binary_textures: 1,
        ..Header::default()
    };
    assert!(matches!(
        MaterialSection::parse(&chunk(header, &body), 0),
        Err(MaterialError::Cursor(_))
    ));
}

#[test]
fn an_empty_texture_name_is_legal_and_zero_length() {
    let mut body = binary_material(0, 0, 0, 1, 0);
    body.extend_from_slice(&u32s(&[0]));
    body.extend_from_slice(&u32s(&[0]));
    body.extend_from_slice(&names(&[""]));

    let header = Header {
        binary_materials: 1,
        binary_textures: 1,
        ..Header::default()
    };
    let section = MaterialSection::parse(&chunk(header, &body), 0).expect("empty name");
    let entry = section.binary.textures.first().expect("one entry");
    assert_eq!(section.binary.name(entry), b"");
    assert_eq!(section.consumed_bytes, MIN_CHUNK_LEN + 9 + 8 + 1);
}

#[test]
fn a_zero_in_the_second_uv_animation_array_sets_model_flag_four() {
    let build = |second: u32| {
        let mut body = binary_material(0, 0, 0, 0, 0);
        body.extend_from_slice(&u32s(&[7]));
        body.extend_from_slice(&u32s(&[second]));
        let header = Header {
            binary_materials: 1,
            binary_uv_anims: 1,
            ..Header::default()
        };
        chunk(header, &body)
    };

    let section = MaterialSection::parse(&build(0), 0).expect("zero second word");
    assert_eq!(section.contributed_model_flags, 0x4);
    assert_eq!(
        section.binary.uv_anims.first(),
        Some(&UvAnimEntry {
            unknown_0: 7,
            unknown_1: 0
        })
    );

    let section = MaterialSection::parse(&build(1), 0).expect("non-zero second word");
    assert_eq!(section.contributed_model_flags, 0);
}

#[test]
fn a_zero_material_count_consumes_nothing_even_when_layers_are_declared() {
    // Both parsers return success before touching the cursor when their
    // material count is zero, so the layer bytes the header declares are
    // never read. Reproduced deliberately, not by accident.
    let header = Header {
        layered_materials: 0,
        layered_layers: 40,
        binary_materials: 0,
        binary_layers: 40,
        binary_textures: 40,
        binary_uv_anims: 40,
        ..Header::default()
    };
    let section = MaterialSection::parse(&chunk(header, &[]), 0).expect("nothing to read");
    assert_eq!(section.consumed_bytes, MIN_CHUNK_LEN);
    assert_eq!(section.layered.layers, []);
    assert_eq!(section.binary.layers, []);
}

#[test]
fn an_implausible_count_fails_before_allocating() {
    // 65 535 texture entries claimed in a chunk with 16 bytes left. The
    // range check fires first here, which is the client's order too.
    let mut body = binary_material(0, 0, 0, 0xFF, 0);
    body.extend_from_slice(&[0u8; 16]);
    let header = Header {
        binary_materials: 1,
        binary_textures: 0xFFFF,
        ..Header::default()
    };
    let err = MaterialSection::parse(&chunk(header, &body), 0).unwrap_err();
    assert!(
        matches!(err, MaterialError::TextureRangeMismatch { .. }),
        "{err:?}"
    );

    // With the ranges tiling, the count itself is what fails, through
    // `bounded_count` — so no multi-megabyte Vec is ever sized.
    let mut body = Vec::new();
    for _ in 0..0xFFu16 {
        body.extend_from_slice(&binary_material(0, 0, 0, 0xFF, 0));
    }
    let header = Header {
        binary_materials: 0xFF,
        binary_textures: 0xFE01,
        ..Header::default()
    };
    let err = MaterialSection::parse(&chunk(header, &body), 0).unwrap_err();
    assert!(matches!(err, MaterialError::Cursor(_)), "{err:?}");
}

#[test]
fn an_implausible_pre_material_table_count_fails_before_allocating() {
    let header = Header {
        table_18: 0xFFFF,
        ..Header::default()
    };
    let err = MaterialSection::parse(&chunk(header, &[0u8; 8]), 0).unwrap_err();
    assert!(matches!(err, MaterialError::Cursor(_)), "{err:?}");
}

/// A fixture exercising every section at once, so the truncation sweep
/// crosses every section boundary.
fn full_fixture() -> (Header, Vec<u8>) {
    let mut body = vec![0u8; LIGHT_RECORD_LEN];

    // Layered: one material, two layers, op bytes present.
    body.extend_from_slice(&layered_material(0x06, 3, 2, 2));
    body.extend_from_slice(&layered_layer_arrays(
        &[0x0040, 0x0005],
        &[-2, 1],
        &[0, 9],
        &[6, 12],
        &[0x81, 0x00],
        Some(&[5, 3]),
    ));

    // Binary: two materials, two layers, two textures, one UV animation.
    body.extend_from_slice(&binary_material(0x14, 9, 1, 1, 2));
    body.extend_from_slice(&binary_material(0x28, 8, 3, 1, 4));
    body.extend_from_slice(&0x1234u16.to_le_bytes());
    body.extend_from_slice(&0x5678u16.to_le_bytes());
    body.extend_from_slice(&[0x80, 0x01]);
    body.extend_from_slice(&[5, 2]);
    body.extend_from_slice(&u32s(&[1, 2]));
    body.extend_from_slice(&u32s(&[3, 4]));
    body.extend_from_slice(&names(&["one.atex", "two.attx"]));
    body.extend_from_slice(&u32s(&[11]));
    body.extend_from_slice(&u32s(&[0]));

    let header = Header {
        section_flags: 0x20,
        layered_materials: 1,
        layered_layers: 2,
        binary_materials: 2,
        binary_layers: 2,
        binary_textures: 2,
        binary_uv_anims: 1,
        op_selector: 1,
        lights: 1,
        ..Header::default()
    };
    (header, body)
}

#[test]
fn the_full_fixture_parses_and_consumes_exactly_its_material_area() {
    let (header, body) = full_fixture();
    let bytes = chunk(header, &body);
    let section = MaterialSection::parse(&bytes, 4).expect("full fixture");
    assert_eq!(section.consumed_bytes, bytes.len());
    assert_eq!(section.layered.materials.len(), 1);
    assert_eq!(section.layered.layers.len(), 2);
    assert_eq!(section.binary.materials.len(), 2);
    assert_eq!(section.binary.layers.len(), 2);
    assert_eq!(section.binary.textures.len(), 2);
    assert_eq!(section.binary.uv_anims.len(), 1);
    assert_eq!(section.header.section_flags, 0x20);

    let material = section.layered.materials.first().expect("one material");
    assert_eq!(section.layered.layers_of(material).len(), 2);
    // b0 == 0x06 sets word0 bits 0x20000, 0x80000 and 0x40000, no cull.
    assert_eq!(
        material.flags.word0,
        0x0002_0000 | 0x0008_0000 | 0x0004_0000
    );
    assert_eq!(material.flags.cull(), Cull::None);

    // b0 == 0x14 -> word1 bit 2 -> CCW; b0 == 0x28 -> word1 bit 3 -> CW.
    let binaries = &section.binary.materials;
    assert_eq!(binaries[0].flags.cull(), Cull::Ccw);
    assert_eq!(binaries[1].flags.cull(), Cull::Cw);
    // Both binary materials get word1 bit 1 unconditionally.
    assert_eq!(binaries[0].flags.word1 & 1, 1);
    assert_eq!(binaries[1].flags.word1 & 1, 1);
    // Binary byte 1 is raw, never table-mapped: 9 stays 9, where the
    // layered dialect would have resolved it to 11. It is an `.amat` index.
    assert_eq!(binaries[0].amat_index, 9);
    assert_eq!(binaries[1].amat_index, 8);
    assert_eq!(binaries[0].texture_start, 0);
    assert_eq!(binaries[1].texture_start, 1);

    // The sections after the material area belong to the geometry parse:
    // they are left alone, and `consumed_bytes` finds the boundary.
    let mut longer = bytes.clone();
    longer.extend_from_slice(&[0xCD; 64]);
    let section = MaterialSection::parse(&longer, 4).expect("trailing bytes");
    assert_eq!(section.consumed_bytes, bytes.len());
}

#[test]
fn truncation_at_every_length_fails_cleanly() {
    let (header, body) = full_fixture();
    let bytes = chunk(header, &body);
    for len in 0..bytes.len() {
        let err = MaterialSection::parse(&bytes[..len], 4).unwrap_err();
        assert!(
            matches!(
                err,
                MaterialError::Cursor(_)
                    | MaterialError::ShortChunk { .. }
                    | MaterialError::TextureRangeMismatch { .. }
                    | MaterialError::LayerCountMismatch { .. }
            ),
            "len {len}: {err:?}"
        );
    }
    assert!(MaterialSection::parse(&bytes, 4).is_ok());
}

/// Pins the per-record factors the module docs' allocation bound is
/// computed from. Adding a field to any record moves a number here, so
/// the bound cannot drift silently.
#[test]
fn decoded_records_are_wider_than_their_on_disk_form() {
    use super::binary as bin;
    use super::layered as lay;
    use core::mem::size_of;

    assert_eq!(size_of::<lay::LayeredMaterial>(), 24);
    assert_eq!(lay::MATERIAL_RECORD_LEN, 8);
    assert_eq!(size_of::<lay::LayeredLayer>(), 20);
    assert_eq!(lay::LAYER_BYTES_BASE + lay::LAYER_BYTES_OP, 10);

    assert_eq!(size_of::<bin::BinaryMaterial>(), 24);
    assert_eq!(bin::MATERIAL_RECORD_LEN, 9);
    assert_eq!(size_of::<bin::BinaryLayer>(), 8);
    assert_eq!(bin::LAYER_BYTES_BASE + bin::LAYER_BYTES_OP, 4);

    assert_eq!(size_of::<bin::TextureEntry>(), 16);
    assert_eq!(bin::TEXTURE_ENTRY_LEN, 8);
    assert_eq!(size_of::<bin::UvAnimEntry>(), 8);
    assert_eq!(bin::UV_ANIM_ENTRY_LEN, 8);

    // NOT a ceiling, and it must not be quoted as one. This is
    // the sum of FINAL record widths at the header's u8/u16 count caps --
    // an arithmetic identity that catches a record growing a field. It is
    // blind to peak allocation, because four gather sites hold transients
    // live at once (true peak 2,378,853 B, 1.50x this), and it omits
    // `BinaryMaterials::names` entirely, whose size no header field
    // states. The real bound is input-relative and is asserted below.
    let record_width_sum = 254 * size_of::<lay::LayeredMaterial>()
        + 127 * size_of::<lay::LayeredLayer>()
        + 255 * size_of::<bin::BinaryMaterial>()
        + 255 * size_of::<bin::BinaryLayer>()
        + 65_535 * size_of::<bin::TextureEntry>()
        + 65_535 * size_of::<bin::UvAnimEntry>();
    // Quoted in the module docs as a record-width identity, not a ceiling.
    assert_eq!(record_width_sum, 1_589_636);

    // The 16,796 term in the input-relative bound: the sections whose
    // count is a single byte. Note this is a TERM, not a standalone
    // independent ceiling -- `names` has no header-stated size, so no
    // input-independent ceiling exists for this parser.
    let fixed = 254 * size_of::<lay::LayeredMaterial>()
        + 127 * size_of::<lay::LayeredLayer>()
        + 255 * size_of::<bin::BinaryMaterial>()
        + 255 * size_of::<bin::BinaryLayer>();
    // Also quoted verbatim in the module docs.
    assert_eq!(fixed, 16_796);

    // The input-relative factor: the worst section is the texture table,
    // 8 bytes on disk expanding to 16 decoded plus two transient u32
    // arrays held over the same region while the gather runs.
    // Stated as a product rather than a ratio so no integer division is
    // involved: 8 on-disk bytes carry 16 decoded plus 8 transient.
    assert_eq!(
        size_of::<bin::TextureEntry>() + 2 * size_of::<u32>(),
        3 * bin::TEXTURE_ENTRY_LEN
    );
}

#[test]
fn the_layered_section_span_is_the_clients_own_precheck() {
    // 254 * 8 + 127 * 10 == 3302, the ceiling quoted in the module docs.
    assert_eq!(super::layered::section_len(254, 127, true), Some(3_302));
    assert_eq!(super::layered::section_len(0, 0, false), Some(0));
    assert_eq!(super::layered::section_len(1, 1, false), Some(17));
    assert_eq!(super::layered::section_len(1, 1, true), Some(18));
}

#[test]
fn the_binary_fixed_span_excludes_the_name_table() {
    let header = GeometryHeader {
        version: GEOMETRY_VERSION,
        section_flags: 0,
        layered_material_count: 0,
        binary_material_count: 2,
        binary_texture_count: 2,
        layered_layer_count: 0,
        binary_layer_count: 3,
        binary_uv_anim_count: 1,
        op_selector: OpSelector::new(1).expect("selector 1 is read"),
        model_flags: 0,
        lights_count: 0,
        table_18_count: 0,
    };
    // 2*9 + 3*4 + 2*8 + 1*8 == 54, and not one byte of the name table,
    // whose size no header field states.
    assert_eq!(super::binary::fixed_section_len(&header), Some(54));
}
