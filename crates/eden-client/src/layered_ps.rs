//! The layered materials the client draws with a fixed pixel program instead
//! of their texture stages: three techniques, five variants, built here as
//! `DX9S` passes and drawn through the decoded-pass path
//! (`crate::dx9s_material`).
//!
//! Selection (`select`), for a material whose pixel-shader id is 1 or 2
//! (any other draws its texture stages): two layers in sort band 2 take A
//! (opaque); two layers in any other band take B (blended); three layers whose
//! third op is MODULATE2X take C, only while the map's mod2x latch is set. A
//! and B come as a pair, the second doubling the lit albedo; C exists only
//! doubled.
//!
//! Each is one `ps_1_1` pass over the generated vertex program. Stage 0 reads
//! layer 1 with UV set 0; stage 1 reads layer 0 with the biased view-space
//! reflection (the environment layer); C's stage 2 reads layer 2 with UV set 0.
//! With `t#` the stage texels, `v0` the vertex colour and `m` 2 in the doubled
//! forms, else 1:
//!
//! ```text
//! mask = saturate(2 t0.a - 1)
//! A:  rgb = m (t0.rgb v0.rgb) + t1.rgb mask             alpha = 1
//! B:  rgb = m (t0.rgb v0.rgb) + t1.rgb mask             alpha = saturate(2 t0.a) grModelColor.a
//! C:  rgb = 2 t2.rgb (2 (t0.rgb v0.rgb) + t1.rgb mask)  alpha = saturate(2 t0.a) grModelColor.a
//! ```
//!
//! Every instruction is clamped to `[0, 1]`, and the doubling applies to the
//! product only, never to the environment term.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use eden_assets::material::amat::Grmt;
use eden_assets::material::layered::LayeredMaterial;
use eden_assets::material::types::SortBand;

use crate::dx9s_material::program::{Pass, SamplerRecord};
use crate::dx9s_material::ps::{
    Dst, Instruction, Op, PixelProgram, Reg, RegFile, Src, SrcMod, TexForm,
};
use crate::dx9s_material::{Dx9sPass, state};

/// The three techniques.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layered {
    /// Two layers, sort band 2: opaque.
    A,
    /// Two layers, any other band: alpha-blended, alpha-tested.
    B,
    /// Three layers, third op MODULATE2X, latch set: as B with a third layer.
    C,
}

/// One built technique variant: what a binary material's `.amat` would carry.
#[derive(Debug)]
pub(crate) struct LayeredTechnique {
    /// Its one pass.
    pub(crate) passes: Arc<[Dx9sPass]>,
    /// Its `GRMT`: the band selector and the flag word.
    pub(crate) grmt: Option<Grmt>,
    /// Its pass-0 cull word.
    pub(crate) cull: Option<u32>,
}

/// The five variants: `[A, A doubled, B, B doubled, C]`.
static TECHNIQUES: OnceLock<[Option<LayeredTechnique>; 5]> = OnceLock::new();

/// The current map's mod2x latch ([`set_map_mod2x`]).
static MAP_MOD2X: AtomicBool = AtomicBool::new(false);

/// The material pixel-shader ids (record byte 6) that take a technique.
const PIXEL_SHADER_IDS: std::ops::RangeInclusive<u8> = 1..=2;
/// The sort band that picks A over B.
const SORT_OPAQUE: u8 = 2;
/// The third op C asks for: MODULATE2X.
const OP_MODULATE2X: u32 = 14;

/// `GRMT` band selectors (through `GRMT_SORT_TABLE`) and the flag word.
const BAND_SELECTOR_A: u8 = 1;
const BAND_SELECTOR_BLENDED: u8 = 8;
const GRMT_FLAGS: u16 = 2;

/// The pass's flag word and quality word (cull and fog bits).
const PASS_FLAGS: u32 = 1;
const PASS_QUALITY: u32 = 1;

/// Stage keys: mesh UV set 0, and the biased view-space reflection.
const KEY_UV0: u32 = 0x0;
const KEY_ENV: u32 = 0x2428;
/// A stage with no texture transform.
const NO_TRANSFORM: u32 = u32::MAX;

/// `D3DTEXF_POINT` / `D3DTEXF_LINEAR`.
const TEXF_POINT: u32 = 1;
const TEXF_LINEAR: u32 = 2;
/// `D3DBLEND_SRCALPHA` / `D3DBLEND_INVSRCALPHA`.
const BLEND_SRC_ALPHA: u32 = 5;
const BLEND_INV_SRC_ALPHA: u32 = 6;
/// `D3DCMP_GREATEREQUAL`, and the alpha reference.
const CMP_GREATER_EQUAL: u32 = 7;
const ALPHA_REF: u32 = 1;

/// The engine constant B and C read, and its register.
const MODEL_COLOUR: &str = "grModelColor";
const MODEL_COLOUR_REGISTER: u16 = 0;
/// A named constant's word: `(register count << 16) | register`.
const ONE_REGISTER: u32 = 1 << 16;
/// A's constant alpha, `def c0, 0, 0, 0, 1`.
const ONE_BITS: u32 = 0x3F80_0000;

/// Write masks.
const RGB: u8 = 0b0111;
const ALPHA: u8 = 0b1000;
const ALL: u8 = 0b1111;
/// Swizzles.
const XYZW: [u8; 4] = [0, 1, 2, 3];
const WWWW: [u8; 4] = [3; 4];

/// Sets the map's mod2x latch (`MapTerrain::doubles_models`): which variant of
/// each pair a layered material draws, and whether C draws.
pub fn set_map_mod2x(on: bool) {
    MAP_MOD2X.store(on, Ordering::Relaxed);
}

/// The latch [`set_map_mod2x`] last set.
pub(crate) fn map_mod2x() -> bool {
    MAP_MOD2X.load(Ordering::Relaxed)
}

/// The technique `material` (whose layers' ops are `ops`) draws with under
/// latch `mod2x`, or `None`: it draws its texture stages.
pub(crate) fn select(material: &LayeredMaterial, ops: &[u32], mod2x: bool) -> Option<Layered> {
    if !PIXEL_SHADER_IDS.contains(&material.pixel_shader.get()) {
        return None;
    }
    let sort = material.sort_band.map_or(0, SortBand::get);
    match ops {
        [_, _] if sort == SORT_OPAQUE => Some(Layered::A),
        [_, _] => Some(Layered::B),
        [_, _, OP_MODULATE2X] if mod2x => Some(Layered::C),
        _ => None,
    }
}

/// The built variant [`select`] picks for `material` under latch `mod2x`.
pub(crate) fn technique_for(
    material: &LayeredMaterial,
    ops: &[u32],
    mod2x: bool,
) -> Option<&'static LayeredTechnique> {
    let index = match (select(material, ops, mod2x)?, mod2x) {
        (Layered::A, false) => 0,
        (Layered::A, true) => 1,
        (Layered::B, false) => 2,
        (Layered::B, true) => 3,
        (Layered::C, _) => 4,
    };
    TECHNIQUES
        .get_or_init(|| {
            [
                build(Layered::A, false),
                build(Layered::A, true),
                build(Layered::B, false),
                build(Layered::B, true),
                build(Layered::C, true),
            ]
        })
        .get(index)?
        .as_ref()
}

/// The five built variants' passes, `[A, A doubled, B, B doubled, C]`: test
/// and inspection access for the crates that translate them (the draw reaches
/// them through the materials). A variant the state reader refused is absent.
#[must_use]
pub fn variants() -> Vec<Arc<[Dx9sPass]>> {
    [
        (Layered::A, false),
        (Layered::A, true),
        (Layered::B, false),
        (Layered::B, true),
        (Layered::C, true),
    ]
    .into_iter()
    .filter_map(|(kind, doubled)| build(kind, doubled).map(|t| t.passes))
    .collect()
}

/// Builds one variant; `None` only if the decoded-pass state reader refused it
/// (it reads every state set here).
fn build(kind: Layered, doubled: bool) -> Option<LayeredTechnique> {
    let pass = pass(kind);
    let samplers = samplers(kind);
    let state = state::pass_state(&pass, &samplers).ok()?;
    let constants = match kind {
        Layered::A => Vec::new(),
        Layered::B | Layered::C => vec![(
            MODEL_COLOUR.to_owned(),
            ONE_REGISTER | u32::from(MODEL_COLOUR_REGISTER),
        )],
    };
    let selector = match kind {
        Layered::A => BAND_SELECTOR_A,
        Layered::B | Layered::C => BAND_SELECTOR_BLENDED,
    };
    Some(LayeredTechnique {
        passes: Arc::from([Dx9sPass {
            pass,
            pixel: pixel_program(kind, doubled),
            constants,
            vertex: None,
            samplers,
            state,
        }]),
        grmt: Some(Grmt {
            sort_selector: selector,
            flags: GRMT_FLAGS,
            ..Grmt::default()
        }),
        cull: Some(PASS_QUALITY),
    })
}

/// The stage count: two, or three for C.
const fn stages(kind: Layered) -> u16 {
    match kind {
        Layered::A | Layered::B => 2,
        Layered::C => 3,
    }
}

/// The stages' bits (`t#`, `s#`).
const fn stage_bits(kind: Layered) -> u16 {
    match kind {
        Layered::A | Layered::B => 0b011,
        Layered::C => 0b111,
    }
}

/// The pass record.
fn pass(kind: Layered) -> Pass {
    let render_states = match kind {
        Layered::A => Vec::new(),
        Layered::B | Layered::C => vec![
            (state::RS_ALPHA_TEST_ENABLE, 1),
            (state::RS_SRC_BLEND, BLEND_SRC_ALPHA),
            (state::RS_DEST_BLEND, BLEND_INV_SRC_ALPHA),
            (state::RS_ALPHA_REF, ALPHA_REF),
            (state::RS_ALPHA_FUNC, CMP_GREATER_EQUAL),
            (state::RS_ALPHA_BLEND_ENABLE, 1),
        ],
    };
    let n = usize::from(stages(kind));
    Pass {
        render_states,
        samplers: (0..).take(n).collect(),
        pixel_shader: 0,
        vertex_shader: None,
        stage_keys: [KEY_UV0, KEY_ENV, KEY_UV0].into_iter().take(n).collect(),
        stage_transforms: vec![NO_TRANSFORM; n],
        flags: PASS_FLAGS,
        quality: PASS_QUALITY,
    }
}

/// The samplers: stage 0 reads layer 1, stage 1 layer 0, stage 2 layer 2;
/// linear magnification and minification, point mips, default addressing.
fn samplers(kind: Layered) -> Vec<SamplerRecord> {
    [1, 0, 2]
        .into_iter()
        .take(usize::from(stages(kind)))
        .map(|slot| SamplerRecord {
            slot,
            states: vec![
                (state::SS_MAG_FILTER, TEXF_LINEAR),
                (state::SS_MIN_FILTER, TEXF_LINEAR),
                (state::SS_MIP_FILTER, TEXF_POINT),
            ],
        })
        .collect()
}

const fn reg(file: RegFile, index: u16) -> Reg {
    Reg { file, index }
}

const fn src(reg: Reg, swizzle: [u8; 4], modifier: SrcMod) -> Src {
    Src {
        reg,
        swizzle,
        modifier,
    }
}

/// `op_sat dst.mask, src...` with `shift`.
fn ins(op: Op, (dst, mask, shift): (Reg, u8, i8), sources: &[Src]) -> Instruction {
    Instruction {
        op,
        dst: Dst {
            reg: dst,
            mask,
            saturate: true,
            shift,
        },
        src: sources.to_vec(),
        co_issue: false,
        tex: TexForm::Plain,
    }
}

/// The pixel program.
fn pixel_program(kind: Layered, doubled: bool) -> PixelProgram {
    let t = |n| reg(RegFile::Texture, n);
    let (r0, r1, v0) = (
        reg(RegFile::Temp, 0),
        reg(RegFile::Temp, 1),
        reg(RegFile::Input, 0),
    );
    let c0 = reg(RegFile::Const, 0);
    let plain = |r| src(r, XYZW, SrcMod::None);
    let alpha = |r| src(r, WWWW, SrcMod::None);
    let mut code: Vec<Instruction> = (0..stages(kind))
        .map(|i| Instruction {
            op: Op::TexLd,
            dst: Dst {
                reg: t(i),
                mask: ALL,
                saturate: false,
                shift: 0,
            },
            src: Vec::new(),
            co_issue: false,
            tex: TexForm::Plain,
        })
        .collect();
    let lit_shift = i8::from(doubled || kind == Layered::C);
    code.extend([
        // r0.rgb = m (t0 v0)
        ins(Op::Mul, (r0, RGB, lit_shift), &[plain(t(0)), plain(v0)]),
        // r1.a = saturate(2 t0.a - 1)
        ins(Op::Mov, (r1, ALPHA, 0), &[src(t(0), WWWW, SrcMod::Sign)]),
        // r0.rgb = t1 mask + r0
        ins(Op::Mad, (r0, RGB, 0), &[plain(t(1)), alpha(r1), plain(r0)]),
    ]);
    if kind == Layered::C {
        // r0.rgb = 2 t2 r0
        code.push(ins(Op::Mul, (r0, RGB, 1), &[plain(t(2)), plain(r0)]));
    }
    let defs = match kind {
        Layered::A => {
            // r0.a = 1
            code.push(ins(Op::Mov, (r0, ALPHA, 0), &[alpha(c0)]));
            vec![(0, [0, 0, 0, ONE_BITS])]
        }
        Layered::B | Layered::C => {
            // r0.a = saturate(2 t0.a) grModelColor.a
            code.push(ins(Op::Add, (r0, ALPHA, 0), &[alpha(t(0)), alpha(t(0))]));
            code.push(ins(Op::Mul, (r0, ALPHA, 0), &[alpha(r0), alpha(c0)]));
            Vec::new()
        }
    };
    let used = stage_bits(kind);
    PixelProgram {
        version: (1, 1),
        instructions: code,
        phase: None,
        defs,
        samplers: Vec::new(),
        texcoord_mask: used,
        input_mask: 1,
        sampler_mask: used,
    }
}

#[cfg(test)]
mod tests;
