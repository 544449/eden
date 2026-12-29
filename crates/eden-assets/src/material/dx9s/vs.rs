//! A D3D9 vertex program (`vs_1_1`, `vs_2_0`) decoded into instructions the
//! DX9S vertex translator can emit from — and refused, with the token index
//! and the value, wherever it holds anything this decoder does not implement
//! (as [`super::ps`]: a wrong translation draws a plausible wrong picture, a
//! refusal draws the pass the way it drew before).
//!
//! The token encoding is Direct3D 9's documented one: opcode in bits 0..16,
//! the SM2 instruction length in 24..28; a parameter's register number in
//! 0..11, its type split over 28..31 and 11..13, relative addressing in bit
//! 13, a destination's write mask 16..20 and result modifier 20..24, a
//! source's swizzle 16..24 and modifier 24..28. `vs_1_1` does not state an
//! instruction's length, so the operand counts are the D3D9 reference's.
//!
//! Implemented: the arithmetic every retail authored program uses (on map
//! 289087: `mov add mad mul rcp rsq dp3 dp4 min max slt expp`) and the rest of
//! the `vs_1_1` arithmetic set; `dcl`, `def`, comments. Refused: relative
//! addressing (`a0`), flow control, `defi`/`defb`, `sincos`, the matrix macros,
//! every source modifier but negate, every result modifier but saturate.
//!
//! Source: the token layout is the Direct3D 9 shader reference's (a public specification); Eden's
//! decoder; the programs it reads are the client's.
//!
//! # Parser questions
//!
//! * **Minimum valid input:** a vertex version token and `end` (2 tokens).
//! * **Maximum allocation:** one [`Instruction`] (≤ 3 sources) per token;
//!   bounded by the stream.
//! * **Truncation, unknown version, invalid encoding:** a [`VsRefusal`] naming
//!   the token index and the offending value; nothing partial is returned.

/// The version token's high half for a vertex program.
const VERTEX_VERSION_HIGH: u32 = 0xFFFE;
const VERSION_HIGH_SHIFT: u32 = 16;
/// The highest major version decoded.
const MAX_MAJOR: u8 = 2;
const OPCODE_MASK: u32 = 0xFFFF;
const OP_END: u32 = 0xFFFF;
const OP_COMMENT: u32 = 0xFFFE;
/// A comment's length in DWORDs, bits 16..31.
const COMMENT_SHIFT: u32 = 16;
const COMMENT_MASK: u32 = 0x7FFF;
const LENGTH_SHIFT: u32 = 24;
const LENGTH_MASK: u32 = 0xF;
const REG_NUMBER_MASK: u32 = 0x7FF;
const REG_TYPE_LOW_SHIFT: u32 = 28;
const REG_TYPE_LOW_MASK: u32 = 0x7;
const REG_TYPE_HIGH_SHIFT: u32 = 8;
const REG_TYPE_HIGH_MASK: u32 = 0x18;
const RELATIVE_BIT: u32 = 1 << 13;
const MASK_SHIFT: u32 = 16;
const MASK_BITS: u32 = 0xF;
const RESULT_SHIFT: u32 = 20;
const RESULT_MASK: u32 = 0xF;
const RESULT_SATURATE: u32 = 0x1;
const RESULT_PARTIAL: u32 = 0x2;
const SWIZZLE_SHIFT: u32 = 16;
const MODIFIER_SHIFT: u32 = 24;
const MODIFIER_MASK: u32 = 0xF;
const MODIFIER_NONE: u32 = 0;
const MODIFIER_NEGATE: u32 = 1;
/// `dcl`'s usage token: usage in bits 0..5, its index in 16..20.
const USAGE_MASK: u32 = 0x1F;
const USAGE_INDEX_SHIFT: u32 = 16;
const USAGE_INDEX_MASK: u32 = 0xF;

/// D3D9 register types (`D3DSHADER_PARAM_REGISTER_TYPE`), vertex side.
const REG_TEMP: u32 = 0;
const REG_INPUT: u32 = 1;
const REG_CONST: u32 = 2;
const REG_RASTOUT: u32 = 4;
const REG_ATTROUT: u32 = 5;
const REG_TEXCRDOUT: u32 = 6;

/// A register file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RegFile {
    /// `r#`.
    Temp,
    /// `v#`, an input the `dcl`s name.
    Input,
    /// `c#`.
    Const,
    /// `oPos` (0), `oFog` (1), `oPts` (2).
    RastOut,
    /// `oD#`.
    AttrOut,
    /// `oT#`.
    TexCoordOut,
}

/// One register.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Reg {
    /// Its file.
    pub file: RegFile,
    /// Its number.
    pub index: u16,
}

/// A destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dst {
    /// The register.
    pub reg: Reg,
    /// The write mask, bit 0 = `.x`.
    pub mask: u8,
    /// `_sat`.
    pub saturate: bool,
}

/// A source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Src {
    /// The register.
    pub reg: Reg,
    /// Component `k` reads `swizzle[k]` (0..=3).
    pub swizzle: [u8; 4],
    /// `-src`.
    pub negate: bool,
}

/// The arithmetic decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// `mov`.
    Mov,
    /// `add`.
    Add,
    /// `sub`.
    Sub,
    /// `mad`.
    Mad,
    /// `mul`.
    Mul,
    /// `rcp` (scalar from `.x` of the swizzled source, replicated).
    Rcp,
    /// `rsq` (as `rcp`).
    Rsq,
    /// `dp3`.
    Dp3,
    /// `dp4`.
    Dp4,
    /// `min`.
    Min,
    /// `max`.
    Max,
    /// `slt`.
    Slt,
    /// `sge`.
    Sge,
    /// `exp` (full precision `2^x`, scalar).
    Exp,
    /// `log` (full precision `log2 |x|`, scalar).
    Log,
    /// `expp`: `x = 2^floor(s)`, `y = s - floor(s)`, `z = 2^s`, `w = 1`.
    Expp,
    /// `logp`: as `log`.
    Logp,
    /// `frc`.
    Frc,
    /// `lit`.
    Lit,
    /// `dst`.
    Dst,
    /// `lrp` (`vs_2_0`).
    Lrp,
    /// `abs` (`vs_2_0`).
    Abs,
    /// `nrm` (`vs_2_0`).
    Nrm,
}

impl Op {
    /// The opcode's operation and its source count.
    const fn of(opcode: u32) -> Option<(Self, usize)> {
        Some(match opcode {
            1 => (Self::Mov, 1),
            2 => (Self::Add, 2),
            3 => (Self::Sub, 2),
            4 => (Self::Mad, 3),
            5 => (Self::Mul, 2),
            6 => (Self::Rcp, 1),
            7 => (Self::Rsq, 1),
            8 => (Self::Dp3, 2),
            9 => (Self::Dp4, 2),
            10 => (Self::Min, 2),
            11 => (Self::Max, 2),
            12 => (Self::Slt, 2),
            13 => (Self::Sge, 2),
            14 => (Self::Exp, 1),
            15 => (Self::Log, 1),
            16 => (Self::Lit, 1),
            17 => (Self::Dst, 2),
            18 => (Self::Lrp, 3),
            19 => (Self::Frc, 1),
            35 => (Self::Abs, 1),
            36 => (Self::Nrm, 1),
            78 => (Self::Expp, 1),
            79 => (Self::Logp, 1),
            _ => return None,
        })
    }
}

/// One instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instruction {
    /// What it computes.
    pub op: Op,
    /// Where.
    pub dst: Dst,
    /// From.
    pub src: Vec<Src>,
}

/// One `dcl`: input `v{register}` carries `usage` index `usage_index`
/// (`D3DDECLUSAGE`: 0 position, 3 normal, 5 texcoord, 6 tangent, 7 binormal,
/// 10 colour, ...).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Input {
    /// `D3DDECLUSAGE`.
    pub usage: u8,
    /// Its index (`texcoord3` is 3).
    pub usage_index: u8,
    /// The `v#` it lands in.
    pub register: u16,
}

/// A decoded vertex program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VertexProgram {
    /// `(major, minor)`.
    pub version: (u8, u8),
    /// The instructions, in order.
    pub instructions: Vec<Instruction>,
    /// `def c#, ...`: the register and its four words.
    pub defs: Vec<(u16, [u32; 4])>,
    /// The `dcl`s.
    pub inputs: Vec<Input>,
}

/// Why a program is refused, and where.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VsRefusal {
    /// What.
    pub reason: Refusal,
    /// The token index.
    pub at: u32,
    /// The opcode, register type or modifier it stopped on.
    pub value: u32,
}

/// [`VsRefusal::reason`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The version token is not `0xFFFE____`, or past `vs_2_0`.
    NotVertex,
    /// The stream ends mid-instruction or has no `end`.
    Truncated,
    /// An opcode not implemented.
    Opcode,
    /// A register type not implemented, or relative addressing.
    Register,
    /// A source modifier other than negate.
    Modifier,
    /// A result modifier other than saturate.
    DestModifier,
    /// A zero write mask.
    EmptyMask,
    /// A `vs_2_0` instruction whose stated length is not its operands'.
    Length,
}

impl Refusal {
    /// A short stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::NotVertex => "not a vs_1_1..vs_2_0 version token",
            Self::Truncated => "stream ends mid-instruction",
            Self::Opcode => "opcode not implemented",
            Self::Register => "register type not implemented",
            Self::Modifier => "source modifier not implemented",
            Self::DestModifier => "destination modifier not implemented",
            Self::EmptyMask => "empty write mask",
            Self::Length => "instruction length disagrees",
        }
    }
}

fn refuse(reason: Refusal, at: usize, value: u32) -> VsRefusal {
    VsRefusal {
        reason,
        at: u32::try_from(at).unwrap_or(u32::MAX),
        value,
    }
}

/// Decodes `tokens`, version token first.
///
/// # Errors
///
/// The [`VsRefusal`] for the first thing not implemented.
#[allow(
    clippy::arithmetic_side_effects,
    reason = "`at` indexes a slice it has just read (< len <= isize::MAX); + at most 6"
)]
pub fn decode(tokens: &[u32]) -> Result<VertexProgram, VsRefusal> {
    let token = |at: usize| {
        tokens
            .get(at)
            .copied()
            .ok_or_else(|| refuse(Refusal::Truncated, at, 0))
    };
    let version = token(0)?;
    let [minor, major, _, _] = version.to_le_bytes();
    if version >> VERSION_HIGH_SHIFT != VERTEX_VERSION_HIGH || major > MAX_MAJOR {
        return Err(refuse(Refusal::NotVertex, 0, version));
    }
    let sm2 = major >= 2;
    let mut out = VertexProgram {
        version: (major, minor),
        instructions: Vec::new(),
        defs: Vec::new(),
        inputs: Vec::new(),
    };
    let mut at = 1_usize;
    loop {
        let word = token(at)?;
        let opcode = word & OPCODE_MASK;
        let stated = usize::try_from((word >> LENGTH_SHIFT) & LENGTH_MASK).unwrap_or(0);
        let check = |operands: usize| {
            if sm2 && stated != operands {
                Err(refuse(Refusal::Length, at, word))
            } else {
                Ok(())
            }
        };
        match opcode {
            OP_END => return Ok(out),
            OP_COMMENT => {
                let length = (word >> COMMENT_SHIFT) & COMMENT_MASK;
                at = at
                    .saturating_add(1)
                    .saturating_add(usize::try_from(length).unwrap_or(usize::MAX));
            }
            // `def c#, x, y, z, w`.
            81 => {
                check(5)?;
                let reg = register(token(at + 1)?, at + 1)?;
                if reg.file != RegFile::Const {
                    return Err(refuse(Refusal::Register, at + 1, token(at + 1)?));
                }
                let mut values = [0_u32; 4];
                for (k, v) in values.iter_mut().enumerate() {
                    *v = token(at + 2 + k)?;
                }
                out.defs.push((reg.index, values));
                at += 6;
            }
            // `dcl_usage v#`.
            31 => {
                check(2)?;
                let usage = token(at + 1)?;
                let reg_token = token(at + 2)?;
                let reg = register(reg_token, at + 2)?;
                if reg.file != RegFile::Input {
                    return Err(refuse(Refusal::Register, at + 2, reg_token));
                }
                out.inputs.push(Input {
                    usage: u8::try_from(usage & USAGE_MASK).unwrap_or(u8::MAX),
                    usage_index: u8::try_from((usage >> USAGE_INDEX_SHIFT) & USAGE_INDEX_MASK)
                        .unwrap_or(u8::MAX),
                    register: reg.index,
                });
                at += 3;
            }
            _ => {
                let (op, sources) =
                    Op::of(opcode).ok_or_else(|| refuse(Refusal::Opcode, at, opcode))?;
                check(1 + sources)?;
                let dst = destination(token(at + 1)?, at + 1)?;
                let src = (0..sources)
                    .map(|k| source(token(at + 2 + k)?, at + 2 + k))
                    .collect::<Result<Vec<_>, _>>()?;
                out.instructions.push(Instruction { op, dst, src });
                at += 2 + sources;
            }
        }
    }
}

/// A parameter token's register; relative addressing refused.
fn register(token: u32, at: usize) -> Result<Reg, VsRefusal> {
    if token & RELATIVE_BIT != 0 {
        return Err(refuse(Refusal::Register, at, token));
    }
    let kind = ((token >> REG_TYPE_LOW_SHIFT) & REG_TYPE_LOW_MASK)
        | ((token >> REG_TYPE_HIGH_SHIFT) & REG_TYPE_HIGH_MASK);
    let file = match kind {
        REG_TEMP => RegFile::Temp,
        REG_INPUT => RegFile::Input,
        REG_CONST => RegFile::Const,
        REG_RASTOUT => RegFile::RastOut,
        REG_ATTROUT => RegFile::AttrOut,
        REG_TEXCRDOUT => RegFile::TexCoordOut,
        _ => return Err(refuse(Refusal::Register, at, kind)),
    };
    Ok(Reg {
        file,
        index: u16::try_from(token & REG_NUMBER_MASK).unwrap_or(u16::MAX),
    })
}

fn destination(token: u32, at: usize) -> Result<Dst, VsRefusal> {
    let reg = register(token, at)?;
    let mask = u8::try_from((token >> MASK_SHIFT) & MASK_BITS).unwrap_or(0);
    if mask == 0 {
        return Err(refuse(Refusal::EmptyMask, at, token));
    }
    let result = (token >> RESULT_SHIFT) & RESULT_MASK;
    if result & !(RESULT_SATURATE | RESULT_PARTIAL) != 0 {
        return Err(refuse(Refusal::DestModifier, at, result));
    }
    Ok(Dst {
        reg,
        mask,
        saturate: result & RESULT_SATURATE != 0,
    })
}

fn source(token: u32, at: usize) -> Result<Src, VsRefusal> {
    let reg = register(token, at)?;
    let modifier = (token >> MODIFIER_SHIFT) & MODIFIER_MASK;
    let negate = match modifier {
        MODIFIER_NONE => false,
        MODIFIER_NEGATE => true,
        _ => return Err(refuse(Refusal::Modifier, at, modifier)),
    };
    let swizzle = token >> SWIZZLE_SHIFT;
    #[allow(clippy::arithmetic_side_effects, reason = "k <= 3")]
    let lane = |k: u32| u8::try_from((swizzle >> (2 * k)) & 3).unwrap_or(0);
    Ok(Src {
        reg,
        swizzle: [lane(0), lane(1), lane(2), lane(3)],
        negate,
    })
}
