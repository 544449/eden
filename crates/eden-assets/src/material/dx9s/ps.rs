//! A D3D9 pixel program (`ps_1_1`..`ps_2_0`, the versions retail carries)
//! decoded into instructions the DX9S translator can emit from — and refused,
//! with the token index and the value, wherever it holds anything this
//! decoder does not implement. **It never guesses**: a wrong translation draws
//! a plausible wrong picture, a refusal draws pass 0's fixed-function program
//! and says why.
//!
//! The token encoding is Direct3D 9's documented one (`D3DSHADER_INSTRUCTION_
//! OPCODE_TYPE`, `D3DSHADER_PARAM_*`): opcode in bits 0..16, the SM2
//! instruction length in 24..28, co-issue in 30 (`ps_1_x`); a parameter's
//! register number in 0..11, its type split over 28..31 and 11..13, a
//! destination's write mask 16..20, result modifier 20..24 and shift 24..28, a
//! source's swizzle 16..24 and modifier 24..28.
//!
//! The `ps_1_x` operand counts the stream does not state: `texcoord`/`texcrd`
//! 1/2 operands below/from `ps_1_4`, `texld` 1/2/3 for `ps_1_1`/`ps_1_4`/`ps_2_0`, `cnd`/`cmp`
//! 4. The decoder carries only what the tokens say; what each instruction COMPUTES is the
//!    emitter's. Refused besides the unknown: `_not` (no float meaning) and control bits other than
//!    `ps_2_0` `texldp` / `texldb`.
//!
//! # Parser questions
//!
//! * **Minimum valid input:** a pixel version token and `end` (2 tokens).
//! * **Maximum allocation:** one [`Instruction`] (≤ 3 sources) per token;
//!   bounded by the stream.
//! * **Truncation, unknown version, invalid encoding:** a [`PsRefusal`] naming
//!   the token index and the offending value; nothing partial is returned.

/// The version token's high half for a pixel program.
const PIXEL_VERSION_HIGH: u32 = 0xFFFF;
const VERSION_HIGH_SHIFT: u32 = 16;
/// `ps_2_0`'s major version: instruction lengths stated, `texld d, c, s#`.
const SM2_MAJOR: u8 = 2;
/// `ps_1_4`'s minor version: texture instructions take a source.
const PS_1_4_MINOR: u8 = 4;
/// `nop`.
const OP_NOP: u32 = 0;
/// `dcl`.
const OP_DCL: u32 = 0x1F;
/// `def`.
const OP_DEF: u32 = 0x51;
/// `end`.
const OP_END: u32 = 0xFFFF;
/// `phase` (`ps_1_4`).
const OP_PHASE: u32 = 0xFFFD;
/// A comment block: its length in dwords in bits 16..31.
const OP_COMMENT: u32 = 0xFFFE;

const OPCODE_MASK: u32 = 0xFFFF;
const LENGTH_SHIFT: u32 = 24;
const LENGTH_MASK: u32 = 0x0F00_0000;
const COMMENT_SHIFT: u32 = 16;
const COMMENT_MASK: u32 = 0x7FFF;
const CO_ISSUE: u32 = 0x4000_0000;
/// The instruction-specific control bits 16..24 (`D3DSHADER_INSTRUCTION_
/// OPCODE_TYPE`'s `D3DSP_OPCODESPECIFICCONTROL`).
const CONTROL_MASK: u32 = 0x00FF_0000;
/// `texldp`: `D3DSI_TEXLD_PROJECT`.
const TEXLD_PROJECT: u32 = 0x0001_0000;
/// `texldb`: `D3DSI_TEXLD_BIAS`.
const TEXLD_BIAS: u32 = 0x0002_0000;
const REG_NUMBER_MASK: u32 = 0x7FF;
const RELATIVE: u32 = 0x2000;
const WRITE_MASK_SHIFT: u32 = 16;
const SATURATE: u32 = 0x0010_0000;
/// The result-modifier bits other than saturate: partial precision (a hint
/// the translator may ignore) and centroid (a `dcl` modifier).
const PARTIAL_PRECISION: u32 = 0x0020_0000;
const RESULT_MODIFIER_MASK: u32 = 0x00F0_0000;
const SHIFT_SHIFT: u32 = 24;
const NIBBLE: u32 = 0xF;
const SWIZZLE_SHIFT: u32 = 16;
const SOURCE_MODIFIER_SHIFT: u32 = 24;
/// `dcl`'s sampler texture type, bits 27..31 of its first token.
const SAMPLER_TYPE_SHIFT: u32 = 27;

/// A register file the decoder accepts (`D3DSHADER_PARAM_REGISTER_TYPE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RegFile {
    /// `r#`.
    Temp,
    /// `v#`: the two vertex colours.
    Input,
    /// `c#`.
    Const,
    /// `t#`: the texture register (`ps_1_x`) or texcoord input (`ps_2_0`).
    Texture,
    /// `oC#`.
    ColorOut,
    /// `s#` (`ps_2_0`).
    Sampler,
}

impl RegFile {
    /// The file for a raw register type, or `None` for one not implemented.
    #[must_use]
    pub const fn of(raw: u32) -> Option<Self> {
        match raw {
            0 => Some(Self::Temp),
            1 => Some(Self::Input),
            2 => Some(Self::Const),
            3 => Some(Self::Texture),
            8 => Some(Self::ColorOut),
            10 => Some(Self::Sampler),
            _ => None,
        }
    }
}

/// A register.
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
    /// The register written.
    pub reg: Reg,
    /// Write mask, bit 0 = x.
    pub mask: u8,
    /// `_sat`.
    pub saturate: bool,
    /// `_x2/_x4/_x8` (1..=3) or `_d2/_d4/_d8` (-1..=-3), 0 for none.
    pub shift: i8,
}

/// A source modifier (`D3DSHADER_PARAM_SRCMOD_TYPE`), the ones implemented.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SrcMod {
    /// None.
    None,
    /// `-x`.
    Negate,
    /// `x - 0.5`.
    Bias,
    /// `-(x - 0.5)`.
    BiasNegate,
    /// `2x - 1` (`_bx2`).
    Sign,
    /// `-(2x - 1)`.
    SignNegate,
    /// `1 - x`.
    Complement,
    /// `2x`.
    X2,
    /// `-2x`.
    X2Negate,
    /// `|x|`.
    Abs,
    /// `-|x|`.
    AbsNegate,
    /// `_dz` (`ps_1_4` `texld` / `texcrd` only): `.xy / .z`.
    DivideZ,
    /// `_dw` (`ps_1_4` `texld` / `texcrd` only): `.xy / .w`.
    DivideW,
}

impl SrcMod {
    /// The modifier for a raw nibble, or `None` for one not implemented.
    #[must_use]
    pub const fn of(raw: u32) -> Option<Self> {
        match raw {
            0 => Some(Self::None),
            1 => Some(Self::Negate),
            2 => Some(Self::Bias),
            3 => Some(Self::BiasNegate),
            4 => Some(Self::Sign),
            5 => Some(Self::SignNegate),
            6 => Some(Self::Complement),
            7 => Some(Self::X2),
            8 => Some(Self::X2Negate),
            9 => Some(Self::DivideZ),
            10 => Some(Self::DivideW),
            11 => Some(Self::Abs),
            12 => Some(Self::AbsNegate),
            // 13 `_not`: no float meaning in `ps_1_x`/`ps_2_0`.
            _ => None,
        }
    }

    /// Whether the modifier is a projective divide, which D3D9 allows only on
    /// a `ps_1_4` texture instruction's source.
    #[must_use]
    pub const fn is_divide(self) -> bool {
        matches!(self, Self::DivideZ | Self::DivideW)
    }
}

/// A source operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Src {
    /// The register read.
    pub reg: Reg,
    /// Component `i` reads component `swizzle[i]` (0 = x).
    pub swizzle: [u8; 4],
    /// The modifier.
    pub modifier: SrcMod,
}

/// An instruction, by what it computes: `eden-d3d9`'s, shared with
/// `eden-render`'s translator.
pub use eden_d3d9::PsOp as Op;

/// A `ps_2_0` `texld`'s form, from its control bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TexForm {
    /// `texld`.
    Plain,
    /// `texldp`: the coordinate divided by its `.w`.
    Project,
    /// `texldb`: a level-of-detail bias.
    Bias,
}

/// One instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instruction {
    /// What it computes.
    pub op: Op,
    /// Where it writes.
    pub dst: Dst,
    /// Its sources, in token order.
    pub src: Vec<Src>,
    /// `+` co-issued with the previous one (`ps_1_x`).
    pub co_issue: bool,
    /// [`Op::TexLd`]'s form; [`TexForm::Plain`] for every other op (control
    /// bits on any other op are refused).
    pub tex: TexForm,
}

/// A sampler's declared texture type (`ps_2_0` `dcl_2d` / `dcl_cube` /
/// `dcl_volume`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SamplerKind {
    /// 2D.
    Dim2,
    /// Cube.
    Cube,
    /// Volume.
    Volume,
}

/// A decoded pixel program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PixelProgram {
    /// `(major, minor)`.
    pub version: (u8, u8),
    /// The instructions, in order; [`PixelProgram::phase`] splits `ps_1_4`.
    pub instructions: Vec<Instruction>,
    /// Index into `instructions` where `ps_1_4`'s second phase starts.
    pub phase: Option<usize>,
    /// `def c#, x, y, z, w` as raw IEEE bits.
    pub defs: Vec<(u16, [u32; 4])>,
    /// `ps_2_0` sampler declarations.
    pub samplers: Vec<(u16, SamplerKind)>,
    /// The texcoord sets the program reads.
    pub texcoord_mask: u16,
    /// The vertex colours (`v#`) it reads.
    pub input_mask: u16,
    /// The samplers it reads.
    pub sampler_mask: u16,
}

/// Why a program is refused, and where.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PsRefusal {
    /// What.
    pub reason: Refusal,
    /// The token index.
    pub at: u32,
    /// The opcode, register type or modifier it stopped on.
    pub value: u32,
}

/// [`PsRefusal::reason`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The version token is not `0xFFFF____`.
    NotPixel,
    /// The stream ends mid-instruction or has no `end`.
    Truncated,
    /// An opcode not implemented.
    Opcode,
    /// A register type not implemented, or relative addressing.
    Register,
    /// A source modifier not implemented.
    Modifier,
    /// A destination shift outside `_d8.._x8`, or a result modifier other
    /// than saturate and partial precision.
    DestModifier,
    /// A zero write mask (a misaligned decode).
    EmptyMask,
    /// Instruction control bits other than `texldp` / `texldb` on `texld`.
    Control,
}

impl Refusal {
    /// A short stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::NotPixel => "not a pixel version token",
            Self::Truncated => "stream ends mid-instruction",
            Self::Opcode => "opcode not implemented",
            Self::Register => "register type not implemented",
            Self::Modifier => "source modifier not implemented",
            Self::DestModifier => "destination modifier not implemented",
            Self::EmptyMask => "empty write mask",
            Self::Control => "instruction control bits not implemented",
        }
    }
}

/// Decodes `tokens`, version token first.
///
/// # Errors
///
/// The [`PsRefusal`] for the first thing not implemented.
pub fn decode(tokens: &[u32]) -> Result<PixelProgram, PsRefusal> {
    Decoder::new(tokens)?.run()
}

struct Decoder<'a> {
    tokens: &'a [u32],
    major: u8,
    minor: u8,
    out: PixelProgram,
}

fn refuse(reason: Refusal, at: usize, value: u32) -> PsRefusal {
    PsRefusal {
        reason,
        at: u32::try_from(at).unwrap_or(u32::MAX),
        value,
    }
}

/// `1 << index` within a `u16` mask, or nothing past bit 15.
fn bit(index: u16) -> u16 {
    1_u16.checked_shl(u32::from(index)).unwrap_or(0)
}

impl<'a> Decoder<'a> {
    fn new(tokens: &'a [u32]) -> Result<Self, PsRefusal> {
        let version = *tokens
            .first()
            .ok_or_else(|| refuse(Refusal::Truncated, 0, 0))?;
        if version >> VERSION_HIGH_SHIFT != PIXEL_VERSION_HIGH {
            return Err(refuse(Refusal::NotPixel, 0, version));
        }
        let [minor, major, _, _] = version.to_le_bytes();
        Ok(Self {
            tokens,
            major,
            minor,
            out: PixelProgram {
                version: (major, minor),
                instructions: Vec::new(),
                phase: None,
                defs: Vec::new(),
                samplers: Vec::new(),
                texcoord_mask: 0,
                input_mask: 0,
                sampler_mask: 0,
            },
        })
    }

    fn token(&self, at: usize) -> Result<u32, PsRefusal> {
        self.tokens
            .get(at)
            .copied()
            .ok_or_else(|| refuse(Refusal::Truncated, at, 0))
    }

    /// `ps_1_4`'s texture instructions take a source (`texld r#, t#`,
    /// `texcrd r#, t#`); `ps_1_1`..`ps_1_3`'s do not.
    const fn ps_1_4_or_later(&self) -> bool {
        self.sm2() || self.minor >= PS_1_4_MINOR
    }

    /// `ps_2_0` and later.
    const fn sm2(&self) -> bool {
        self.major >= SM2_MAJOR
    }

    fn run(mut self) -> Result<PixelProgram, PsRefusal> {
        let mut at = 1_usize;
        loop {
            let token = self.token(at)?;
            let op = token & OPCODE_MASK;
            let stated = usize::try_from((token & LENGTH_MASK) >> LENGTH_SHIFT).unwrap_or(0);
            match op {
                OP_END => return Ok(self.out),
                OP_COMMENT => {
                    let len = usize::try_from(token >> COMMENT_SHIFT & COMMENT_MASK).unwrap_or(0);
                    at = at.saturating_add(1).saturating_add(len);
                    continue;
                }
                OP_PHASE => {
                    self.out.phase = Some(self.out.instructions.len());
                    at = at.saturating_add(1).saturating_add(self.length(stated, 0));
                    continue;
                }
                _ => {}
            }
            let consumed = match op {
                OP_NOP => self.length(stated, 0),
                OP_DEF => self.def(at, stated)?,
                OP_DCL => self.dcl(at, stated)?,
                _ => self.instruction(at, token, stated)?,
            };
            at = at.saturating_add(1).saturating_add(consumed);
        }
    }

    /// The tokens after the opcode: stated (SM2+) or `ps_1_x`'s `arity`.
    const fn length(&self, stated: usize, arity: usize) -> usize {
        if self.sm2() { stated } else { arity }
    }

    fn def(&mut self, at: usize, stated: usize) -> Result<usize, PsRefusal> {
        /// `def` is a register then four floats.
        const DEF_TOKENS: usize = 5;
        let len = self.length(stated, DEF_TOKENS);
        let reg = self.operand(at, 0)?;
        if RegFile::of(reg_type(reg)) != Some(RegFile::Const) {
            return Err(refuse(Refusal::Register, at, reg_type(reg)));
        }
        let mut bits = [0_u32; 4];
        for (k, slot) in (1_usize..).zip(bits.iter_mut()) {
            *slot = self.operand(at, k)?;
        }
        self.out.defs.push((reg_number(reg), bits));
        Ok(len)
    }

    fn dcl(&mut self, at: usize, stated: usize) -> Result<usize, PsRefusal> {
        /// `dcl` is a usage token then the register.
        const DCL_TOKENS: usize = 2;
        let len = self.length(stated, DCL_TOKENS);
        let usage = self.operand(at, 0)?;
        let reg = self.operand(at, 1)?;
        let file = RegFile::of(reg_type(reg))
            .ok_or_else(|| refuse(Refusal::Register, at, reg_type(reg)))?;
        let n = reg_number(reg);
        match file {
            RegFile::Sampler => {
                let kind = match usage >> SAMPLER_TYPE_SHIFT & NIBBLE {
                    2 => SamplerKind::Dim2,
                    3 => SamplerKind::Cube,
                    4 => SamplerKind::Volume,
                    other => return Err(refuse(Refusal::Register, at, other)),
                };
                self.out.samplers.push((n, kind));
                self.out.sampler_mask |= bit(n);
            }
            RegFile::Texture => self.out.texcoord_mask |= bit(n),
            RegFile::Input => self.out.input_mask |= bit(n),
            _ => return Err(refuse(Refusal::Register, at, reg_type(reg))),
        }
        Ok(len)
    }

    fn instruction(&mut self, at: usize, token: u32, stated: usize) -> Result<usize, PsRefusal> {
        let op_code = token & OPCODE_MASK;
        let tex_source = usize::from(self.ps_1_4_or_later());
        let (op, sources) = match op_code {
            1 => (Op::Mov, 1),
            2 => (Op::Add, 2),
            3 => (Op::Sub, 2),
            4 => (Op::Mad, 3),
            5 => (Op::Mul, 2),
            6 => (Op::Rcp, 1),
            7 => (Op::Rsq, 1),
            8 => (Op::Dp3, 2),
            9 => (Op::Dp4, 2),
            10 => (Op::Min, 2),
            11 => (Op::Max, 2),
            12 => (Op::Slt, 2),
            13 => (Op::Sge, 2),
            14 => (Op::Exp, 1),
            15 => (Op::Log, 1),
            18 => (Op::Lrp, 3),
            19 => (Op::Frc, 1),
            0x20 => (Op::Pow, 2),
            0x24 => (Op::Nrm, 1),
            0x40 => (Op::TexCoord, tex_source),
            0x41 => (Op::TexKill, 0),
            // `ps_2_0`: `texld d, c, s#`.
            0x42 => (Op::TexLd, if self.sm2() { 2 } else { tex_source }),
            0x50 => (Op::Cnd, 3),
            0x58 => (Op::Cmp, 3),
            _ => return Err(refuse(Refusal::Opcode, at, op_code)),
        };
        let tex = match (op, token & CONTROL_MASK) {
            (_, 0) => TexForm::Plain,
            (Op::TexLd, TEXLD_PROJECT) if self.sm2() => TexForm::Project,
            (Op::TexLd, TEXLD_BIAS) if self.sm2() => TexForm::Bias,
            (_, control) => return Err(refuse(Refusal::Control, at, control)),
        };
        let operands = sources.saturating_add(1);
        let len = self.length(stated, operands);
        if len < operands {
            return Err(refuse(Refusal::Truncated, at, op_code));
        }
        let dst = dst_param(at, self.operand(at, 0)?)?;
        let mut src = Vec::with_capacity(sources);
        for k in 1..operands {
            let token = self.operand(at, k)?;
            let operand = src_param(at, token)?;
            let texture_op = matches!(op, Op::TexLd | Op::TexCoord);
            if operand.modifier.is_divide() && !(texture_op && self.ps_1_4_or_later()) {
                return Err(refuse(
                    Refusal::Modifier,
                    at,
                    token >> SOURCE_MODIFIER_SHIFT & NIBBLE,
                ));
            }
            src.push(operand);
        }
        self.note_reads(op, dst, &src);
        self.out.instructions.push(Instruction {
            op,
            dst,
            src,
            co_issue: token & CO_ISSUE != 0,
            tex,
        });
        Ok(len)
    }

    /// The instruction at `at`'s operand token `k` (0 = the first after the
    /// opcode).
    fn operand(&self, at: usize, k: usize) -> Result<u32, PsRefusal> {
        self.token(at.saturating_add(1).saturating_add(k))
    }

    /// The program's reads, for the vertex-format and binding contract.
    fn note_reads(&mut self, op: Op, dst: Dst, src: &[Src]) {
        for s in src {
            match s.reg.file {
                RegFile::Texture => self.out.texcoord_mask |= bit(s.reg.index),
                RegFile::Input => self.out.input_mask |= bit(s.reg.index),
                RegFile::Sampler => self.out.sampler_mask |= bit(s.reg.index),
                _ => {}
            }
        }
        // `ps_1_x` texture instructions name the sampler (and, for `tex t#` /
        // `texcoord t#`, the texcoord) by the DESTINATION's number.
        if !self.sm2() {
            match op {
                Op::TexLd => {
                    self.out.sampler_mask |= bit(dst.reg.index);
                    if src.is_empty() {
                        self.out.texcoord_mask |= bit(dst.reg.index);
                    }
                }
                Op::TexCoord if src.is_empty() => {
                    self.out.texcoord_mask |= bit(dst.reg.index);
                }
                _ => {}
            }
        }
    }
}

/// A destination parameter token of the instruction at `at`.
fn dst_param(at: usize, token: u32) -> Result<Dst, PsRefusal> {
    /// `_x8` / `_d8`: the widest shift D3D9 encodes for a pixel program.
    const MAX_SHIFT: i8 = 3;
    /// The 4-bit shift field is signed: 9..15 are -7..-1.
    const SIGNED_FROM: i8 = 8;
    const SIGN_SPAN: i8 = 16;
    let reg = register(at, token)?;
    let mask = u8::try_from(token >> WRITE_MASK_SHIFT & NIBBLE).unwrap_or(0);
    if mask == 0 {
        return Err(refuse(Refusal::EmptyMask, at, token));
    }
    let modifiers = token & RESULT_MODIFIER_MASK & !(SATURATE | PARTIAL_PRECISION);
    if modifiers != 0 {
        return Err(refuse(Refusal::DestModifier, at, token));
    }
    let raw = i8::try_from(token >> SHIFT_SHIFT & NIBBLE).unwrap_or(0);
    let shift = if raw > SIGNED_FROM {
        raw.checked_sub(SIGN_SPAN).unwrap_or(i8::MIN)
    } else {
        raw
    };
    if !(-MAX_SHIFT..=MAX_SHIFT).contains(&shift) {
        return Err(refuse(Refusal::DestModifier, at, token));
    }
    Ok(Dst {
        reg,
        mask,
        saturate: token & SATURATE != 0,
        shift,
    })
}

/// A source parameter token of the instruction at `at`.
fn src_param(at: usize, token: u32) -> Result<Src, PsRefusal> {
    /// Each component's two swizzle bits, from x up.
    const COMPONENT_SHIFTS: [u32; 4] = [0, 2, 4, 6];
    const COMPONENT_MASK: u32 = 3;
    let reg = register(at, token)?;
    let raw_modifier = token >> SOURCE_MODIFIER_SHIFT & NIBBLE;
    let modifier =
        SrcMod::of(raw_modifier).ok_or_else(|| refuse(Refusal::Modifier, at, raw_modifier))?;
    let swizzle_bits = token >> SWIZZLE_SHIFT;
    let swizzle = COMPONENT_SHIFTS
        .map(|shift| u8::try_from(swizzle_bits >> shift & COMPONENT_MASK).unwrap_or(0));
    Ok(Src {
        reg,
        swizzle,
        modifier,
    })
}

/// `D3DSHADER_PARAM_REGISTER_TYPE`, packed over bits 28..31 (type bits 0..3)
/// and 11..13 (type bits 3..5).
const fn reg_type(token: u32) -> u32 {
    const LOW_SHIFT: u32 = 28;
    const LOW_MASK: u32 = 0x7;
    const HIGH_SHIFT: u32 = 8;
    const HIGH_MASK: u32 = 0x18;
    (token >> LOW_SHIFT & LOW_MASK) | (token >> HIGH_SHIFT & HIGH_MASK)
}

fn reg_number(token: u32) -> u16 {
    u16::try_from(token & REG_NUMBER_MASK).unwrap_or(u16::MAX)
}

fn register(at: usize, token: u32) -> Result<Reg, PsRefusal> {
    if token & RELATIVE != 0 {
        return Err(refuse(Refusal::Register, at, token));
    }
    let raw = reg_type(token);
    let file = RegFile::of(raw).ok_or_else(|| refuse(Refusal::Register, at, raw))?;
    Ok(Reg {
        file,
        index: reg_number(token),
    })
}

#[cfg(test)]
mod tests;
