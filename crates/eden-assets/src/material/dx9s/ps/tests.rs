#![allow(clippy::expect_used, clippy::indexing_slicing)]

use super::{Op, Refusal, Reg, RegFile, SamplerKind, SrcMod, TexForm, decode};

// Parameter tokens, built from the documented encoding.
const PARAM: u32 = 0x8000_0000;
const TEMP: u32 = 0;
const INPUT: u32 = 0x1000_0000;
const CONST: u32 = 0x2000_0000;
const TEXTURE: u32 = 0x3000_0000;
/// Type 8: low bits 0, high bits `1 << 11`.
const COLOR_OUT: u32 = 0x0800;
/// Type 10: low bits 2, high bits `1 << 11`.
const SAMPLER: u32 = 0x2000_0800;
const FULL: u32 = 0xF << 16;
const XYZ: u32 = 0x7 << 16;
/// `.xyzw`.
const IDENTITY: u32 = 0xE4 << 16;
/// `.wwww`.
const WWWW: u32 = 0xFF << 16;
const SAT: u32 = 0x0010_0000;
const X2_SHIFT: u32 = 1 << 24;
const BX2: u32 = 4 << 24;
const END: u32 = 0xFFFF;
const PHASE: u32 = 0xFFFD;
const CO_ISSUE: u32 = 0x4000_0000;

fn dst(file: u32, n: u32, mask: u32) -> u32 {
    PARAM | file | mask | n
}

fn src(file: u32, n: u32, swizzle: u32) -> u32 {
    PARAM | file | swizzle | n
}

/// **`ps_1_1`: `tex t0; mul_x2 r0.xyz, t0, v0.w`** — the green smoke's
/// shape: the texture register is both coordinate and result, the
/// fade multiplies the colour, the shift and swizzle carried; `tex` reads
/// sampler 0 and texcoord 0 by its DESTINATION. Fails on: `tex` given a source
/// in `ps_1_1` (every later token misread); the replicate swizzle or the shift
/// dropped.
#[test]
fn a_ps_1_1_program_decodes_with_its_destination_sampler() {
    let tokens = [
        0xFFFF_0101,
        0x42,
        dst(TEXTURE, 0, FULL),
        5,
        dst(TEMP, 0, XYZ) | X2_SHIFT,
        src(TEXTURE, 0, IDENTITY),
        src(INPUT, 0, WWWW),
        END,
    ];
    let program = decode(&tokens).expect("decodes");
    assert_eq!(program.version, (1, 1));
    assert_eq!(program.instructions.len(), 2);
    let tex = &program.instructions[0];
    assert_eq!((tex.op, tex.src.len()), (Op::TexLd, 0));
    let mul = &program.instructions[1];
    assert_eq!(mul.op, Op::Mul);
    assert_eq!((mul.dst.mask, mul.dst.shift), (0b0111, 1));
    assert_eq!(mul.src[1].swizzle, [3; 4]);
    assert_eq!(
        mul.src[1].reg,
        Reg {
            file: RegFile::Input,
            index: 0
        }
    );
    assert_eq!(
        (
            program.sampler_mask,
            program.texcoord_mask,
            program.input_mask
        ),
        (1, 1, 1)
    );
}

/// **`ps_1_4`: a phase, a source on `texld`, `_bx2`, `_sat`, co-issue** —
/// the flame's shape. Fails on: `texld` sized as dst-only (the stream decodes
/// as garbage after it), the phase index lost, the co-issue bit or `_bx2`
/// dropped.
#[test]
fn a_ps_1_4_program_keeps_its_phase_and_modifiers() {
    let tokens = [
        0xFFFF_0104,
        0x42,
        dst(TEMP, 0, FULL),
        src(TEXTURE, 0, IDENTITY),
        2 | CO_ISSUE,
        dst(TEMP, 2, 0x2 << 16) | SAT,
        src(TEMP, 0, IDENTITY) | BX2,
        src(CONST, 0, IDENTITY),
        PHASE,
        0x42,
        dst(TEMP, 1, FULL),
        src(TEMP, 0, IDENTITY),
        END,
    ];
    let program = decode(&tokens).expect("decodes");
    assert_eq!(program.phase, Some(2));
    let add = &program.instructions[1];
    assert!(add.co_issue && add.dst.saturate);
    assert_eq!(add.src[0].modifier, SrcMod::Sign);
    let dependent = &program.instructions[2];
    assert_eq!(dependent.src[0].reg.file, RegFile::Temp);
    assert_eq!(program.sampler_mask, 0b11, "texld r# names sampler #");
}

/// **`ps_2_0`: stated lengths, `def`, `dcl_2d` / `dcl_cube`, `texld` on a
/// sampler register, `oC0`.** Fails on: the length field ignored (`dcl`'s two
/// tokens read as an instruction), the cube kind lost, the `def` bits
/// converted.
#[test]
fn a_ps_2_0_program_reads_its_declarations() {
    let def_bits = [0x3F80_0000, 0, 0xBF00_0000, 0x4000_0000];
    let tokens = [
        0xFFFF_0200,
        0x0500_0051,
        dst(CONST, 1, FULL),
        def_bits[0],
        def_bits[1],
        def_bits[2],
        def_bits[3],
        0x0200_001F,
        0x9000_0000,
        dst(SAMPLER, 0, FULL),
        0x0200_001F,
        0x9800_0000,
        dst(SAMPLER, 1, FULL),
        0x0200_001F,
        0x8000_0000,
        dst(TEXTURE, 0, 0x3 << 16),
        0x0300_0042,
        dst(TEMP, 0, FULL),
        src(TEXTURE, 0, IDENTITY),
        src(SAMPLER, 0, IDENTITY),
        0x0200_0001,
        dst(COLOR_OUT, 0, FULL),
        src(TEMP, 0, IDENTITY),
        END,
    ];
    let program = decode(&tokens).expect("decodes");
    assert_eq!(program.defs, vec![(1, def_bits)]);
    assert_eq!(
        program.samplers,
        vec![(0, SamplerKind::Dim2), (1, SamplerKind::Cube)]
    );
    assert_eq!(program.instructions.len(), 2);
    let texld = &program.instructions[0];
    assert_eq!(
        texld.src.iter().map(|s| s.reg.file).collect::<Vec<_>>(),
        [RegFile::Texture, RegFile::Sampler],
        "texld d, coord, s#"
    );
    assert_eq!(program.instructions[1].dst.reg.file, RegFile::ColorOut);
    assert_eq!(program.texcoord_mask, 1);
}

/// **The destination shift is a signed nibble**: 1..3 `_x2/_x4/_x8`,
/// 15..13 `_d2/_d4/_d8` — fails on: `_d2` read as a positive shift (and so
/// refused as `_x16`+).
#[test]
fn a_divide_shift_decodes_negative() {
    for (nibble, shift) in [(1_u32, 1_i8), (3, 3), (15, -1), (14, -2), (13, -3)] {
        let tokens = [
            0xFFFF_0101,
            1,
            dst(TEMP, 0, FULL) | nibble << 24,
            src(TEMP, 1, IDENTITY),
            END,
        ];
        let program = decode(&tokens).expect("decodes");
        assert_eq!(program.instructions[0].dst.shift, shift, "nibble {nibble}");
    }
}

/// **`cnd`, and `_dw` on a `ps_1_4` texture source** (in 112 and 6 retail
/// programs). Fails on `cnd` refused or sized wrong, or `_dw` dropped.
#[test]
fn cnd_and_a_projective_texture_source_decode() {
    let tokens = [
        0xFFFF_0104,
        0x42,
        dst(TEMP, 0, FULL),
        src(TEXTURE, 0, IDENTITY) | 10 << 24,
        0x50,
        dst(TEMP, 0, FULL),
        src(TEMP, 0, WWWW),
        src(TEMP, 1, IDENTITY),
        src(TEMP, 2, IDENTITY),
        END,
    ];
    let program = decode(&tokens).expect("decodes");
    assert_eq!(program.instructions[0].src[0].modifier, SrcMod::DivideW);
    assert_eq!(program.instructions[1].op, Op::Cnd);
    assert_eq!(program.instructions[1].src.len(), 3);
}

/// **`texldp` / `texldb` are carried; any other control bits are refused.**
/// Retail holds 5 `texldp`. Fails on: the control bits dropped, so a
/// projective read samples unprojected; or decoded on an op they do not belong
/// to.
#[test]
fn texld_control_bits_are_carried_and_others_refused() {
    let texld = |control: u32| {
        [
            0xFFFF_0200,
            0x0300_0042 | control,
            dst(TEMP, 0, FULL),
            src(TEXTURE, 0, IDENTITY),
            src(SAMPLER, 0, IDENTITY),
            END,
        ]
    };
    let form = |control| decode(&texld(control)).expect("decodes").instructions[0].tex;
    assert_eq!(form(0), TexForm::Plain);
    assert_eq!(form(1 << 16), TexForm::Project);
    assert_eq!(form(2 << 16), TexForm::Bias);
    let both = decode(&texld(3 << 16)).expect_err("both bits");
    assert_eq!((both.reason, both.value), (Refusal::Control, 3 << 16));
    let mov = [
        0xFFFF_0200,
        0x0201_0001,
        dst(TEMP, 0, FULL),
        src(TEMP, 1, IDENTITY),
        END,
    ];
    let refusal = decode(&mov).expect_err("control on mov");
    assert_eq!((refusal.reason, refusal.at), (Refusal::Control, 1));
    let ps_1_4 = [
        0xFFFF_0104,
        0x0001_0042,
        dst(TEMP, 0, FULL),
        src(TEXTURE, 0, IDENTITY),
        END,
    ];
    assert_eq!(
        decode(&ps_1_4)
            .expect_err("ps_1_4 texld has no control")
            .reason,
        Refusal::Control
    );
}

/// **Every refusal names itself and where** — an opcode not implemented
/// (`texbem`), `_not` (no float meaning), relative addressing, the `_dz`
/// modifier outside a `ps_1_4` texture instruction, a `_x16` shift, an empty
/// write mask, a stream with no `end`, a vertex version. Fails on any of them
/// decoded as something.
#[test]
fn what_is_not_implemented_is_refused_with_its_place() {
    let v = 0xFFFF_0101;
    let mov = |d: u32, s: u32| [v, 1, d, s, END];
    let cases: [(&str, Vec<u32>, Refusal, u32); 8] = [
        (
            "_not",
            mov(dst(TEMP, 0, FULL), src(TEMP, 1, IDENTITY) | 13 << 24).to_vec(),
            Refusal::Modifier,
            1,
        ),
        (
            "texbem",
            vec![
                v,
                0x43,
                dst(TEXTURE, 1, FULL),
                src(TEXTURE, 0, IDENTITY),
                END,
            ],
            Refusal::Opcode,
            1,
        ),
        (
            "relative addressing",
            mov(dst(TEMP, 0, FULL), src(CONST, 0, IDENTITY) | 0x2000).to_vec(),
            Refusal::Register,
            1,
        ),
        (
            "_dz",
            mov(dst(TEMP, 0, FULL), src(TEMP, 1, IDENTITY) | 9 << 24).to_vec(),
            Refusal::Modifier,
            1,
        ),
        (
            "_x16",
            mov(dst(TEMP, 0, FULL) | 4 << 24, src(TEMP, 1, IDENTITY)).to_vec(),
            Refusal::DestModifier,
            1,
        ),
        (
            "empty mask",
            mov(dst(TEMP, 0, 0), src(TEMP, 1, IDENTITY)).to_vec(),
            Refusal::EmptyMask,
            1,
        ),
        (
            "no end",
            vec![v, 1, dst(TEMP, 0, FULL), src(TEMP, 1, IDENTITY)],
            Refusal::Truncated,
            4,
        ),
        ("vertex", vec![0xFFFE_0101, END], Refusal::NotPixel, 0),
    ];
    for (what, tokens, reason, at) in cases {
        let refusal = decode(&tokens).expect_err(what);
        assert_eq!((refusal.reason, refusal.at), (reason, at), "{what}");
    }
}
