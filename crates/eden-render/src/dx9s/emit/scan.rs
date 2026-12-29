//! Pass 1: every operand checked, and what the program touches recorded.

use super::{COLOUR_TEMP, Usage};
use crate::dx9s::{
    File, Instruction, MAX_COLOURS, MAX_CONSTANTS, MAX_SAMPLERS, MAX_TEMPS, MAX_TEXCOORDS, Op,
    Program, Reg, SamplerKind, TexForm, TranslateError, Version,
};
use std::collections::{BTreeSet, HashMap};

/// Checks every operand and records what the program touches.
pub(super) fn scan(program: &Program) -> Result<Usage, TranslateError> {
    let version = program.version;
    let mut usage = Usage::default();
    if !version.sm2() {
        // `r0` is the `ps_1_x` colour, read at the end whether written or not.
        usage.temps.insert(COLOUR_TEMP);
    }
    let declared: HashMap<u16, SamplerKind> = program.samplers.iter().copied().collect();
    let defs: BTreeSet<u16> = program.defs.iter().map(|&(c, _)| c).collect();
    for (at, ins) in program.instructions.iter().enumerate() {
        let arity = match ins.op {
            Op::Mov | Op::Rcp | Op::Rsq | Op::Exp | Op::Log | Op::Frc | Op::Nrm => 1,
            Op::Add
            | Op::Sub
            | Op::Mul
            | Op::Dp3
            | Op::Dp4
            | Op::Min
            | Op::Max
            | Op::Slt
            | Op::Sge
            | Op::Pow => 2,
            Op::Mad | Op::Lrp | Op::Cmp | Op::Cnd => 3,
            Op::TexKill => 0,
            Op::TexCoord | Op::TexLd => match (ins.op, version.sm2(), version.ps_1_4_or_later()) {
                (Op::TexCoord, true, _) => {
                    return Err(TranslateError::Unsupported {
                        at,
                        what: "texcoord/texcrd in ps_2_0",
                    });
                }
                (_, true, _) => 2,
                (_, false, true) => 1,
                (_, false, false) => 0,
            },
        };
        if ins.src.len() != arity || (ins.op != Op::TexLd && ins.tex != TexForm::Plain) {
            return Err(TranslateError::Operands { at, op: ins.op });
        }
        for s in &ins.src {
            if s.reg.file == File::Sampler && !(ins.op == Op::TexLd && version.sm2()) {
                return Err(TranslateError::UnreadableSource {
                    at,
                    file: s.reg.file,
                });
            }
            note_read(&mut usage, version, &defs, at, s.reg)?;
        }
        note_write(&mut usage, version, at, ins)?;
        if ins.op == Op::TexKill {
            note_read(&mut usage, version, &defs, at, ins.dst.reg)?;
        }
        if ins.op == Op::TexLd || (ins.op == Op::TexCoord && !version.ps_1_4_or_later()) {
            note_texture_op(&mut usage, version, at, ins, &declared)?;
        }
    }
    if version.sm2() && !usage.writes_colour_out {
        return Err(TranslateError::NoOutput);
    }
    Ok(usage)
}

pub(super) fn in_range(at: usize, reg: Reg, limit: u16) -> Result<u16, TranslateError> {
    if reg.index < limit {
        Ok(reg.index)
    } else {
        Err(TranslateError::RegisterOutOfRange {
            at,
            file: reg.file,
            index: reg.index,
        })
    }
}

pub(super) fn note_read(
    usage: &mut Usage,
    version: Version,
    defs: &BTreeSet<u16>,
    at: usize,
    reg: Reg,
) -> Result<(), TranslateError> {
    match reg.file {
        File::Temp => {
            usage.temps.insert(in_range(at, reg, MAX_TEMPS)?);
        }
        File::Input => {
            usage.colours.insert(in_range(at, reg, MAX_COLOURS)?);
        }
        // A `def`'d constant is baked in, not read from the block.
        File::Const => {
            in_range(at, reg, MAX_CONSTANTS)?;
            if !defs.contains(&reg.index) {
                usage.constants.insert(reg.index);
            }
        }
        File::Texture => {
            let t = in_range(at, reg, MAX_TEXCOORDS)?;
            usage.texcoords.insert(t);
            if !version.ps_1_4_or_later() {
                usage.texture_regs.insert(t);
            }
        }
        File::Sampler => {
            in_range(at, reg, MAX_SAMPLERS)?;
        }
        File::ColorOut => return Err(TranslateError::UnreadableSource { at, file: reg.file }),
    }
    Ok(())
}

pub(super) fn note_write(
    usage: &mut Usage,
    version: Version,
    at: usize,
    ins: &Instruction,
) -> Result<(), TranslateError> {
    if ins.op == Op::TexKill {
        return Ok(());
    }
    let reg = ins.dst.reg;
    match reg.file {
        File::Temp => {
            usage.temps.insert(in_range(at, reg, MAX_TEMPS)?);
        }
        File::Texture if !version.ps_1_4_or_later() => {
            let t = in_range(at, reg, MAX_TEXCOORDS)?;
            usage.texcoords.insert(t);
            usage.texture_regs.insert(t);
        }
        File::ColorOut if version.sm2() && reg.index == 0 => usage.writes_colour_out = true,
        File::ColorOut if version.sm2() => {
            return Err(TranslateError::RegisterOutOfRange {
                at,
                file: reg.file,
                index: reg.index,
            });
        }
        _ => return Err(TranslateError::ReadOnlyDestination { at, file: reg.file }),
    }
    Ok(())
}

/// The sampler (and, below `ps_1_4`, the coordinate set) a texture
/// instruction names.
pub(super) fn note_texture_op(
    usage: &mut Usage,
    version: Version,
    at: usize,
    ins: &Instruction,
    declared: &HashMap<u16, SamplerKind>,
) -> Result<(), TranslateError> {
    if version.sm2() {
        let sampler = ins
            .src
            .get(1)
            .map(|s| s.reg)
            .ok_or(TranslateError::Operands { at, op: ins.op })?;
        let s = in_range(at, sampler, MAX_SAMPLERS)?;
        let kind = *declared
            .get(&s)
            .ok_or(TranslateError::UndeclaredSampler { at, index: s })?;
        usage.samplers.insert(s, kind);
        return Ok(());
    }
    let n = ins.dst.reg.index;
    if !version.ps_1_4_or_later() {
        if ins.dst.reg.file != File::Texture {
            return Err(TranslateError::Operands { at, op: ins.op });
        }
        usage
            .texcoords
            .insert(in_range(at, ins.dst.reg, MAX_TEXCOORDS)?);
    }
    if ins.op == Op::TexLd {
        let s = in_range(
            at,
            Reg {
                file: File::Sampler,
                index: n,
            },
            MAX_SAMPLERS,
        )?;
        // Below `ps_2_0` the BOUND texture decides (D3D9 has no `dcl`): the
        // caller declares a cube in `Program::samplers`, else 2D.
        usage
            .samplers
            .insert(s, declared.get(&s).copied().unwrap_or(SamplerKind::Dim2));
    }
    Ok(())
}
