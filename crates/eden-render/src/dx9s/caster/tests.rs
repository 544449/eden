//! The output-alpha walk on a retail program (model 127119's layered `ps_1_1`)
//! and on the refusals.

use super::{AlphaRefusal, Keep, OutputAlpha, TexelAlpha, TexelSource, keep, output_alpha};
use crate::dx9s::draw::Constants;
use crate::dx9s::tests::options;
use crate::dx9s::{
    Dest, Dialect, File, Instruction, Modifier, Op, Program, Reg, Source, TexForm, Version,
};
use crate::mesh::AlphaTest;

const PS_1_1: Version = Version { major: 1, minor: 1 };
const RGB: u8 = 0b0111;
const A: u8 = 0b1000;
const ALL: u8 = 0b1111;
const XYZW: [u8; 4] = [0, 1, 2, 3];
const WWWW: [u8; 4] = [3; 4];

fn s(file: File, index: u16, swizzle: [u8; 4], modifier: Modifier) -> Source {
    Source {
        reg: Reg { file, index },
        swizzle,
        modifier,
    }
}

fn ins(op: Op, dst: (File, u16, u8, bool), src: Vec<Source>, co_issue: bool) -> Instruction {
    Instruction {
        op,
        dst: Dest {
            reg: Reg {
                file: dst.0,
                index: dst.1,
            },
            mask: dst.2,
            saturate: dst.3,
            shift: 0,
        },
        src,
        co_issue,
        tex: TexForm::Plain,
    }
}

/// Model 127119's pass 0: `r0.a = t0.a_sat2 * c0.a`.
fn crystal() -> Program {
    use File::{Const, Input, Temp, Texture};
    Program {
        version: PS_1_1,
        instructions: vec![
            ins(Op::TexLd, (Texture, 0, ALL, false), vec![], false),
            ins(Op::TexLd, (Texture, 1, ALL, false), vec![], false),
            ins(
                Op::Add,
                (Temp, 0, A, true),
                vec![
                    s(Texture, 0, WWWW, Modifier::Bias),
                    s(Texture, 0, WWWW, Modifier::Bias),
                ],
                false,
            ),
            ins(
                Op::Mul,
                (Temp, 1, RGB, false),
                vec![
                    s(Texture, 0, XYZW, Modifier::None),
                    s(Input, 0, XYZW, Modifier::None),
                ],
                false,
            ),
            ins(
                Op::Add,
                (Texture, 0, A, true),
                vec![
                    s(Texture, 0, WWWW, Modifier::None),
                    s(Texture, 0, WWWW, Modifier::None),
                ],
                true,
            ),
            ins(
                Op::Mad,
                (Temp, 0, RGB, false),
                vec![
                    s(Texture, 1, XYZW, Modifier::None),
                    s(Temp, 0, WWWW, Modifier::None),
                    s(Temp, 1, XYZW, Modifier::None),
                ],
                false,
            ),
            ins(
                Op::Mul,
                (Temp, 0, A, false),
                vec![
                    s(Texture, 0, WWWW, Modifier::None),
                    s(Const, 0, WWWW, Modifier::None),
                ],
                true,
            ),
        ],
        defs: vec![],
        samplers: vec![],
    }
}

fn white() -> Constants {
    let mut block: Constants = [[0.0; 4]; crate::dx9s::MAX_CONSTANTS as usize];
    block[0] = [1.0; 4];
    block
}

/// The crystal's alpha is `sat(2 * s0.a)` on UV set 0 — the stage path's
/// layer 0 (sampler 1) is not it. Fails if the walk loses the doubling, the
/// saturate or the sampler.
#[test]
fn the_crystal_cuts_by_twice_sampler_0_alpha() {
    let alpha = output_alpha(&crystal(), &options(Dialect::D3d9), &[0, 0x2428], &white());
    let expected = OutputAlpha::Texel(TexelAlpha {
        source: TexelSource {
            sampler: 0,
            uv_set: 0,
            channel: 3,
        },
        scale: 2.0,
        bias: 0.0,
        low: 0.0,
        high: 1.0,
    });
    assert_eq!(alpha, Ok(expected));
    let test = AlphaTest {
        greater_equal: true,
        reference: 1.0 / 255.0,
    };
    assert_eq!(
        keep(&expected, Some(test)),
        Keep::Cut {
            greater_equal: true,
            reference: 0.5 / 255.0
        }
    );
}

/// A vertex colour in the alpha, a generated coordinate and a constant.
#[test]
fn what_the_walk_cannot_state_is_refused() {
    use File::{Input, Temp, Texture};
    let mut vertex = crystal();
    if let Some(last) = vertex.instructions.last_mut() {
        last.src = vec![
            s(Texture, 0, WWWW, Modifier::None),
            s(Input, 0, WWWW, Modifier::None),
        ];
    }
    assert_eq!(
        output_alpha(&vertex, &options(Dialect::D3d9), &[0], &white()),
        Err(AlphaRefusal::Unresolved)
    );
    assert_eq!(
        output_alpha(&crystal(), &options(Dialect::D3d9), &[0x2428], &white()),
        Err(AlphaRefusal::Coordinate)
    );
    let constant = Program {
        instructions: vec![ins(
            Op::Mov,
            (Temp, 0, ALL, false),
            vec![s(File::Const, 0, XYZW, Modifier::None)],
            false,
        )],
        ..crystal()
    };
    let alpha = output_alpha(&constant, &options(Dialect::D3d9), &[], &white());
    assert_eq!(alpha, Ok(OutputAlpha::Constant(1.0)));
    let test = AlphaTest {
        greater_equal: false,
        reference: 0.5,
    };
    assert_eq!(keep(&OutputAlpha::Constant(1.0), Some(test)), Keep::Nothing);
}
