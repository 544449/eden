#![allow(
    clippy::indexing_slicing,
    clippy::expect_used,
    clippy::float_cmp,
    reason = "test fixtures: literal keys and small fixed arrays; the block copies floats bit for bit"
)]

use super::{
    KEY_NONE, KeyRefusal, LightingRefusal, MESH_UV_INPUTS, VertexInputs, VertexRefusal,
    VertexUniform, lighting, stage_keys,
};

/// Every stage key the retail picked passes carry that `dx9s.vert` supports.
const RETAIL_SUPPORTED: [u32; 17] = [
    0, 1, 2, 3, 0x22B, 0x238, 0x239, 0x23B, 0x42B, 0x2238, 0x2428, 0x242B, 0x2438, 0x8000, 0x8001,
    0x8002, 0x8003,
];

/// **The retail vocabulary is accepted and packed four per row**; `-1`
/// stays `-1`; a UV set the mesh lacks is accepted (it reads zero).
/// Fails on: a retail key refused, the packing transposed.
#[test]
fn the_retail_vocabulary_is_accepted() {
    for key in RETAIL_SUPPORTED {
        assert_eq!(
            stage_keys(&[key], MESH_UV_INPUTS, false).map(|k| k[0][0]),
            Ok(key),
            "{key:#x}"
        );
    }
    let keys = [0x8000, 1, KEY_NONE, 0x22B, 0x2238, 0x239, 0x8004];
    let packed = stage_keys(&keys, MESH_UV_INPUTS, false).expect("accepted");
    assert_eq!(
        packed,
        [
            [0x8000, 1, KEY_NONE, 0x22B],
            [0x2238, 0x239, 0x8004, KEY_NONE]
        ]
    );
}

/// **The tangent-space vocabulary is accepted on a mesh with the frame**
/// (retail `0x19`, `0x1A`, `0x219`, `0x21A`, `0x6021A`; eye and normal too),
/// and refused without it — except the normal, a constant that needs none.
/// Fails on: a tangent key packed for a frameless mesh (the shader would read
/// the aliased position as a frame), a retail tangent key refused with one.
#[test]
fn tangent_keys_need_the_frame() {
    for key in [0x19, 0x1A, 0x219, 0x21A, 0x6_021A, 0x18, 0x218] {
        assert_eq!(
            stage_keys(&[key], MESH_UV_INPUTS, true).map(|k| k[0][0]),
            Ok(key),
            "{key:#x}"
        );
        assert_eq!(
            stage_keys(&[key], MESH_UV_INPUTS, false),
            Err(KeyRefusal::TangentSpace { stage: 0, key }),
            "{key:#x}"
        );
    }
    assert_eq!(
        stage_keys(&[0x1B], MESH_UV_INPUTS, false).map(|k| k[0][0]),
        Ok(0x1B)
    );
}

/// **A colour-output stage takes an `oD` register, not a texcoord, and its
/// colour needs nothing from the lighting request**; a third is refused, and
/// so are `.wyzx` without a colour output and a colour output on a
/// non-tangent generated vector. Fails on: three colour stages packed, the
/// lighting check counting a stage-written colour as unlit.
#[test]
fn colour_output_stages_take_od_registers() {
    let frame = VertexInputs {
        uv_sets: 1,
        has_normal: true,
        has_frame: true,
        directional: 2,
        tex_trans: [[[0.0; 4]; 2]; 8],
    };
    assert!(VertexUniform::new(&[0, 0x6_021A], 0, 0b01, &frame).is_ok());
    assert_eq!(
        VertexUniform::new(&[0, 0x1A], 0, 0b01, &frame).map(|b| b.config),
        Err(VertexRefusal::Lighting(LightingRefusal::Unwritten(0)))
    );
    assert_eq!(
        stage_keys(&[0x2_001A; 3], MESH_UV_INPUTS, true),
        Err(KeyRefusal::ColourOutputs(3))
    );
    for key in [0x4_021A, 0x6_0239, 0x2_0239] {
        assert_eq!(
            stage_keys(&[key], MESH_UV_INPUTS, true),
            Err(KeyRefusal::Unsupported { stage: 0, key }),
            "{key:#x}"
        );
    }
}

/// **Everything else is refused, by class**: unsupported bits (`0x100`,
/// `0x10000`), unsupported kinds and spaces, a UV set past the layout's four
/// that the mesh does carry, more than 7 stages. Fails on: any of them packed,
/// which the shader would draw as NaN or as a neighbour's arm.
#[test]
fn every_other_key_is_refused_by_class() {
    let bits = |key| KeyRefusal::Bits { stage: 0, key };
    let unsupported = |key| KeyRefusal::Unsupported { stage: 0, key };
    for (key, refusal) in [
        (0x33B, bits(0x33B)),
        (0x1_0001, bits(0x1_0001)),
        (0x8_022B, bits(0x8_022B)),
        (0x2_022B, unsupported(0x2_022B)),
        (0x1C, unsupported(0x1C)),
        (0x2C, unsupported(0x2C)),
        (0x0B, unsupported(0x0B)),
        (0x29, unsupported(0x29)),
        (0x08, unsupported(0x08)),
        (0x0D, unsupported(0x0D)),
        (0x0E, unsupported(0x0E)),
        (0x2A, unsupported(0x2A)),
        (0x12, unsupported(0x12)),
        (0x2001, unsupported(0x2001)),
    ] {
        assert_eq!(
            stage_keys(&[key], MESH_UV_INPUTS, true),
            Err(refusal),
            "{key:#x}"
        );
    }
    assert_eq!(
        stage_keys(&[0x8004], 6, true),
        Err(KeyRefusal::UvSet {
            stage: 0,
            key: 0x8004
        })
    );
    assert_eq!(
        stage_keys(&[0, 0x19], MESH_UV_INPUTS, false),
        Err(KeyRefusal::TangentSpace {
            stage: 1,
            key: 0x19
        })
    );
    assert_eq!(
        stage_keys(&[0; 8], MESH_UV_INPUTS, true),
        Err(KeyRefusal::Stages(8))
    );
}

/// **The lighting request is supported for `oD0`, `oD1`, N·V, the wrap and the
/// halved output, and must write every colour the program reads.** Fails on: a
/// bit the generator does not read accepted, the mod2x pair refused, a program
/// reading `v0` drawn with a dual-only request.
#[test]
fn the_lighting_request_must_cover_the_reads() {
    for (request, colours) in [
        (0, 0),
        (1, 0b01),
        (2, 0b10),
        (3, 0b11),
        (5, 0b01),
        (7, 0b10),
        (8 | 1, 0b01),
        (0x10 | 2, 0b10),
        (0x1F, 0b11),
    ] {
        assert_eq!(
            lighting(request, colours),
            Ok(request),
            "{request} {colours}"
        );
    }
    assert_eq!(lighting(0x20 | 1, 0), Err(LightingRefusal::Bits(0x21)));
    assert_eq!(
        lighting(0x8000_0000, 0),
        Err(LightingRefusal::Bits(0x8000_0000))
    );
    assert_eq!(lighting(2, 0b11), Err(LightingRefusal::Unwritten(0)));
    assert_eq!(lighting(1, 0b10), Err(LightingRefusal::Unwritten(1)));
}

/// **The block packs what the shader reads**: stage count, UV sets, the
/// request, the directional count capped at the rig's two with the normal
/// bit, and two transform rows per stage. Fails on: a field in the wrong lane,
/// the cap or the normal bit dropped.
#[test]
fn the_block_packs_what_the_shader_reads() {
    let mut tex_trans = [[[0.0; 4]; 2]; 8];
    tex_trans[1] = [[1.0, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 8.0]];
    let inputs = VertexInputs {
        uv_sets: 2,
        has_normal: true,
        has_frame: false,
        directional: 3,
        tex_trans,
    };
    let block = VertexUniform::new(&[0, 0x8001], 3, 0b11, &inputs).expect("accepted");
    assert_eq!(block.config, [2, 2, 3, 2 | 0x100]);
    let framed = VertexInputs {
        has_frame: true,
        ..inputs
    };
    assert_eq!(
        VertexUniform::new(&[0x1A], 3, 0b11, &framed).map(|b| b.config[3]),
        Ok(2 | 0x100 | 0x200)
    );
    assert_eq!(block.tex_trans[2], [1.0, 2.0, 3.0, 4.0]);
    assert_eq!(block.tex_trans[3], [5.0, 6.0, 7.0, 8.0]);
    let flat = VertexInputs {
        has_normal: false,
        directional: 1,
        ..inputs
    };
    assert_eq!(
        VertexUniform::new(&[], 1, 0, &flat).map(|b| b.config[3]),
        Ok(1)
    );
    assert_eq!(
        VertexUniform::new(&[0x19], 1, 0, &inputs).map(|b| b.config),
        Err(VertexRefusal::Key(KeyRefusal::TangentSpace {
            stage: 0,
            key: 0x19
        }))
    );
}
