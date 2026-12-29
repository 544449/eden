#![allow(clippy::expect_used, clippy::indexing_slicing)]

use super::{
    MAX_TSS_STAGES, StageClamp, StageDesc, StageProgram, StageRefusal, StageTexCoord, TssArg,
    TssArgRef, TssChannel, TssOp,
};
use eden_assets::material::stages::{GR_TEXOP_TO_D3D, PLAIN_ROW};

/// The ten ops the client's stage-op table can name, by `D3DTEXTUREOP`.
const REACHABLE: [u32; 10] = [2, 3, 4, 5, 7, 11, 13, 15, 16, 18];

/// Fails on: Accepting `DISABLE`, `BUMPENVMAP` or an op the table never
/// produces (drawn as something invented); refusing a reachable one.
#[test]
fn exactly_the_reachable_ops_are_accepted_and_disable_is_the_trap() {
    for d3d in 0..64 {
        let got = TssOp::from_d3d(d3d);
        if REACHABLE.contains(&d3d) {
            assert_eq!(got.map(TssOp::d3d), Ok(d3d), "D3DTOP {d3d}");
        } else {
            let refusal = got.expect_err("refused");
            assert_eq!(refusal, StageRefusal::Op { d3d });
            assert_eq!(refusal.is_trap(), d3d == 1, "only DISABLE is the trap");
        }
    }
}

/// Every row of the translate table (`GR_TEXOP_TO_D3D` column 0, then Eden's
/// `PLAIN_ROW`) maps to an accepted op or to the trap — nothing else. Fails on
/// a reachable op left out.
#[test]
fn every_translate_row_is_an_op_or_the_trap() {
    let rows: Vec<u32> = GR_TEXOP_TO_D3D
        .iter()
        .chain([&PLAIN_ROW])
        .map(|row| row.d3d_op)
        .collect();
    let traps: u32 = rows
        .iter()
        .zip(0u32..)
        .filter(|(d3d, _)| TssOp::from_d3d(**d3d).is_err_and(|e| e.is_trap()))
        .map(|(_, row)| 1u32 << row)
        .fold(0, |a, b| a | b);
    assert_eq!(traps, 0x16_1716, "the trapped rows are the client's mask");
    // Row 23 (BUMPENVMAP) is the only other refusal.
    for (row, d3d) in rows.iter().enumerate() {
        let ok = TssOp::from_d3d(*d3d).is_ok();
        assert_eq!(ok, *d3d != 1 && row != 23, "row {row}");
    }
}

/// The shader's op codes are the Rust ones. Fails on a reordered `TSS_*`
/// constant (every op draws as its neighbour).
#[test]
fn the_glsl_op_codes_match() {
    let glsl = include_str!("../../../shaders/stage_program.glsl");
    for (name, op) in [
        ("TSS_SELECTARG1", TssOp::SelectArg1),
        ("TSS_SELECTARG2", TssOp::SelectArg2),
        ("TSS_MODULATE", TssOp::Modulate),
        ("TSS_MODULATE2X", TssOp::Modulate2x),
        ("TSS_ADD", TssOp::Add),
        ("TSS_ADDSMOOTH", TssOp::AddSmooth),
        ("TSS_BLENDTEXTUREALPHA", TssOp::BlendTextureAlpha),
        ("TSS_BLENDTEXTUREALPHAPM", TssOp::BlendTextureAlphaPm),
        ("TSS_BLENDCURRENTALPHA", TssOp::BlendCurrentAlpha),
        ("TSS_MODULATEALPHA_ADDCOLOR", TssOp::ModulateAlphaAddColour),
    ] {
        let line = format!("const uint {name} = {}u;", op.code());
        assert!(glsl.contains(&line), "{line}");
    }
}

/// The shader's header masks and shifts are the Rust ones. Fails on the present
/// mask read at another shift, or a mask wider or narrower than the seven stage
/// bits.
#[test]
fn the_glsl_header_layout_matches() {
    let glsl = include_str!("../../../shaders/stage_program.glsl");
    for line in [
        format!("const uint PROGRAM_STAGE_BITS = {}u;", super::STAGE_BITS),
        format!(
            "const uint PROGRAM_PRESENT_SHIFT = {}u;",
            super::HEADER_PRESENT_SHIFT
        ),
        format!(
            "const uint PROGRAM_PLATE_SHIFT = {}u;",
            super::HEADER_PLATE_SHIFT
        ),
        format!(
            "const uint PROGRAM_SATURATE_SHIFT = {}u;",
            super::HEADER_SATURATE_SHIFT
        ),
        format!(
            "const uint STAGE_UV_XFORM_SHIFT = {}u;",
            super::STAGE_UV_XFORM_SHIFT
        ),
        format!(
            "const uint STAGE_ADDRESS_SHIFT = {}u;",
            super::STAGE_ADDRESS_SHIFT
        ),
        format!(
            "const uint STAGE_BIAS_PLUS_SHIFT = {}u;",
            super::STAGE_BIAS_PLUS_SHIFT
        ),
    ] {
        assert!(glsl.contains(&line), "{line}");
    }
    assert!(glsl.contains("(p0.x >> PROGRAM_PRESENT_SHIFT) & PROGRAM_STAGE_BITS"));
    assert!(glsl.contains("((p0.x >> PROGRAM_SATURATE_SHIFT) & 1u) != 0u"));
    // The UV-transform block's row is record word 9, the third row's `.y`.
    assert_eq!(super::UV_BLOCK_WORD, 9);
    assert!(glsl.contains("stage_uv_xform(w, p2.y, "));
}

fn textured(colour: TssOp, slot: u8) -> StageDesc {
    StageDesc {
        colour: TssChannel::new(colour, TssArg::Texture, TssArg::Current),
        alpha: TssChannel::PASS_THROUGH,
        texture: Some(slot),
        tex_coord: StageTexCoord::Uv(0),
    }
}

/// Each textured stage's address code rides its word's bits 29-30 (bit 0 U, bit
/// 1 V); a textureless stage's bits are dropped, and a slot's code is its FIRST
/// stage's. Fails on the bits not packed, U / V swapped, a textureless stage
/// keeping its bit, the slot taking the last stage's code.
#[test]
fn clamped_axes_pack_into_the_stage_words() {
    use super::StageAxes;
    let untextured = StageDesc {
        colour: TssChannel::new(TssOp::SelectArg1, TssArg::Current, TssArg::Current),
        alpha: TssChannel::PASS_THROUGH,
        texture: None,
        tex_coord: StageTexCoord::Uv(0),
    };
    let program = StageProgram::new(&[
        textured(TssOp::Modulate, 0),
        textured(TssOp::Modulate, 1),
        untextured,
        textured(TssOp::Modulate, 0),
    ])
    .expect("valid");
    let plain = program.words(0b11, [255; 4], StageClamp::Gles);
    let clamped = program.with_clamped_axes(StageAxes {
        u: 0b0000_0101,
        v: 0b1000_1110,
    });
    assert_eq!(
        clamped.clamped_axes(),
        StageAxes {
            u: 0b0001,
            v: 0b1010
        },
        "stage 2 has no texture; bit 7 is past the program"
    );
    let words = clamped.words(0b11, [255; 4], StageClamp::Gles);
    let code = |i: usize| (words[i + 1] >> 29) & 3;
    assert_eq!([code(0), code(1), code(2), code(3)], [1, 2, 0, 2]);
    for i in 0..4 {
        assert_eq!(words[i + 1] & !(3 << 29), plain[i + 1], "stage {i}");
    }
    assert_eq!(
        clamped.slot_address_codes(),
        [1, 2, 0, 0, 0, 0, 0],
        "slot 0 takes stage 0's code, not stage 3's"
    );
    assert_eq!(program.slot_address_codes(), [0; MAX_TSS_STAGES]);
}

/// **A prop stage's texFlags LOD bias rides record word 10**
/// (`stage_program.glsl` `stage_lod_bias`, read as `p2.z`): bit `i` = stage `i`
/// at -0.5 (`0x8000`, also over `0x4000`), bit 8 + `i` = +0.5 (`0x4000`); a
/// textureless stage and a stage without the bits take none, the option makes
/// no difference, and the other words are as before. Fails on the old record
/// (word 10 zero: the client's -0.5 on 18919 retail model layers never
/// applied).
#[test]
fn a_stages_lod_bias_rides_record_word_10() {
    let untextured = StageDesc {
        colour: TssChannel::new(TssOp::SelectArg1, TssArg::Current, TssArg::Current),
        alpha: TssChannel::PASS_THROUGH,
        texture: None,
        tex_coord: StageTexCoord::Uv(0),
    };
    let program = StageProgram::new(&[
        textured(TssOp::Modulate, 0),
        textured(TssOp::Modulate, 1),
        untextured,
        textured(TssOp::Modulate, 0),
        textured(TssOp::Modulate, 1),
    ])
    .expect("valid");
    let plain = program.words(0b11, [255; 4], StageClamp::Gles);
    let biased = program.with_stage_tex_flags(&[0x8000, 0x4000, 0x8000, 0xC000, 0x2900]);
    let words = biased.words(0b11, [255; 4], StageClamp::Gles);
    assert_eq!(words[10], 0b1001 | 0b0010 << 8);
    assert_eq!(plain[10], 0);
    for i in (0..12).filter(|&i| i != 10) {
        assert_eq!(words[i], plain[i], "word {i}");
    }
    let glsl = include_str!("../../../shaders/stage_program.glsl");
    assert!(glsl.contains("stage_lod_bias(p2.z, i)"));
}

/// The word layout `stage_program.glsl` decodes. Fails on a field at the wrong
/// shift (an arg read as an op; a slot read as a complement).
#[test]
fn words_pack_the_documented_layout() {
    let stage = StageDesc {
        colour: TssChannel {
            op: TssOp::Modulate2x,
            arg1: TssArgRef::plain(TssArg::Texture),
            arg2: TssArgRef {
                source: TssArg::TFactor,
                complement: true,
            },
        },
        alpha: TssChannel {
            op: TssOp::BlendCurrentAlpha,
            arg1: TssArgRef {
                source: TssArg::Diffuse,
                complement: true,
            },
            arg2: TssArgRef::plain(TssArg::Current),
        },
        texture: Some(5),
        tex_coord: StageTexCoord::CameraReflection,
    };
    let program = StageProgram::new(&[textured(TssOp::Modulate, 0), stage]).expect("valid");
    let words = program.words(0b010_0001, [1, 2, 3, 4], StageClamp::Gles);
    assert_eq!(words[0], 2 | 0b010_0001 << 8, "count | present << 8");
    let w = words[2];
    assert_eq!(w & 0xF, 3, "colour op MODULATE2X");
    assert_eq!(w >> 4 & 0xF, 8, "alpha op BLENDCURRENTALPHA");
    assert_eq!(w >> 8 & 7, 0, "colour arg1 TEXTURE");
    assert_eq!(w >> 11 & 7, 3 | 4, "colour arg2 ~TFACTOR");
    assert_eq!(w >> 14 & 7, 2 | 4, "alpha arg1 ~DIFFUSE");
    assert_eq!(w >> 17 & 7, 1, "alpha arg2 CURRENT");
    assert_eq!(w >> 20 & 7, 5, "slot");
    assert_eq!(w >> 23 & 7, 6, "texcoord -3 = code 6");
    assert_eq!(words[1] >> 23 & 7, 0, "UV set 0 = code 0");
    assert_eq!(words[3..8], [0; 5], "unused stages are zero");
    assert_eq!(words[8], 0x0403_0201, "TFACTOR RGBA8, r low byte");
    assert_eq!(words[9..], [0; 3]);
    // A textureless stage's slot field is 7.
    let bare = StageDesc {
        colour: TssChannel::new(TssOp::Modulate, TssArg::Diffuse, TssArg::Current),
        alpha: TssChannel::PASS_THROUGH,
        texture: None,
        tex_coord: StageTexCoord::Uv(0),
    };
    let words = StageProgram::new(&[bare])
        .expect("valid")
        .words(0, [255; 4], StageClamp::Gles);
    assert_eq!(words[1] >> 20 & 7, 7);
}

/// Plate stages ride in word 0's bits 16-22, beside count and present, and only
/// the seven stage bits survive. Fails on the mask at another shift (it would
/// read as present slots).
#[test]
fn plate_stages_pack_into_the_header() {
    let program = StageProgram::new(&[textured(TssOp::Modulate, 0), textured(TssOp::Modulate, 1)])
        .expect("valid");
    assert_eq!(program.plate_stages(), 0);
    let plated = program.with_plate_stages(0b1000_0010);
    assert_eq!(plated.plate_stages(), 0b10);
    let words = plated.words(0b11, [255; 4], StageClamp::Gles);
    assert_eq!(words[0], 2 | 0b11 << 8 | 0b10 << 16);
    assert_eq!(
        words[1..],
        program.words(0b11, [255; 4], StageClamp::Gles)[1..]
    );
}

/// The per-stage clamp is header bit 24 and nothing else. Fails on the default
/// clamping (the default path does not), the D3D9 setting not reaching the
/// header, or the bit landing in a stage word.
#[test]
fn the_stage_clamp_rides_header_bit_24_and_defaults_off() {
    assert_eq!(StageClamp::default(), StageClamp::Gles);
    let program = StageProgram::new(&[textured(TssOp::Modulate2x, 0)]).expect("valid");
    let off = program.words(1, [255; 4], StageClamp::Gles);
    let on = program.words(1, [255; 4], StageClamp::D3d9);
    assert_eq!(off[0], 1 | 1 << 8);
    assert_eq!(on[0], off[0] | 1 << 24);
    assert_eq!(on[1..], off[1..]);
}

/// `EDEN_STAGE_CLAMP=1` and nothing else selects the clamp. Fails on any other
/// value, or unset, clamping.
#[test]
fn the_stage_clamp_env_selects_d3d9_only_on_1() {
    assert_eq!(super::STAGE_CLAMP_ENV, "EDEN_STAGE_CLAMP");
    let expected = if std::env::var(super::STAGE_CLAMP_ENV).as_deref() == Ok("1") {
        StageClamp::D3d9
    } else {
        StageClamp::Gles
    };
    assert_eq!(StageClamp::from_env(), expected);
}

/// Each refusal names its reason. Fails on an empty or eight-stage program, a
/// slot past the table, a TEXTURE read with no texture, or a texcoord the
/// vertex stage does not emit, accepted and drawn.
#[test]
fn malformed_programs_are_refused() {
    assert_eq!(StageProgram::new(&[]), Err(StageRefusal::Empty));
    let eight = [textured(TssOp::Modulate, 0); MAX_TSS_STAGES + 1];
    assert_eq!(
        StageProgram::new(&eight),
        Err(StageRefusal::TooManyStages { count: 8 })
    );
    assert!(StageProgram::new(&eight[..MAX_TSS_STAGES]).is_ok());
    assert_eq!(
        StageProgram::new(&[textured(TssOp::Modulate, 7)]),
        Err(StageRefusal::Slot { stage: 0, slot: 7 })
    );
    let mut bare = textured(TssOp::Modulate, 0);
    bare.texture = None;
    assert_eq!(
        StageProgram::new(&[textured(TssOp::Add, 0), bare]),
        Err(StageRefusal::TextureArgWithoutTexture { stage: 1 })
    );
    // SELECTARG2 never reads arg1, so a TEXTURE there is not a read.
    bare.colour = TssChannel::new(TssOp::SelectArg2, TssArg::Texture, TssArg::Current);
    assert!(StageProgram::new(&[bare]).is_ok());
    // A set past 3 is not emitted.
    let mut s = textured(TssOp::Modulate, 0);
    s.tex_coord = StageTexCoord::Uv(4);
    assert_eq!(
        StageProgram::new(&[s]),
        Err(StageRefusal::TexCoord {
            stage: 0,
            tex_coord: StageTexCoord::Uv(4)
        })
    );
}

/// **A REMAPPED GENERATED COORDINATE KEEPS ITS CODE AND SETS STAGE WORD BIT 31;
/// NOTHING ELSE SETS IT.** Fails on the bit missing, set on the raw codes, or
/// the code changed.
#[test]
fn a_remapped_generated_coordinate_sets_bit_31() {
    for (tex_coord, code, remap) in [
        (StageTexCoord::CameraPosition, 4, 0),
        (StageTexCoord::CameraPositionRemapped, 4, 1),
        (StageTexCoord::CameraNormal, 5, 0),
        (StageTexCoord::CameraNormalRemapped, 5, 1),
        (StageTexCoord::CameraReflection, 6, 0),
        (StageTexCoord::Uv(0), 0, 0),
        // UV sets 0-3 are emitted.
        (StageTexCoord::Uv(1), 1, 0),
        (StageTexCoord::Uv(3), 3, 0),
    ] {
        let mut s = textured(TssOp::Modulate, 0);
        s.tex_coord = tex_coord;
        let words = StageProgram::new(&[s])
            .expect("emitted")
            .words(1, [255; 4], StageClamp::Gles);
        assert_eq!(words[1] >> 23 & 7, code, "{tex_coord:?}");
        assert_eq!(words[1] >> 31, remap, "{tex_coord:?}");
    }
}
