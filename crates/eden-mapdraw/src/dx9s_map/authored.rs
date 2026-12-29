//! A pass's AUTHORED vertex program mapped into the renderer's vertex
//! translator (`eden_render::dx9s::vs`): the decoded tokens field for field,
//! the `dcl`s onto the mesh's vertex input, and each named constant onto its
//! source — the engine's transforms, haze and clock by name, the model colour
//! and the material's own values into the pass block's uniform slots. Anything
//! unnamed or unmapped is refused (the pass then draws on the stage path),
//! never zero-filled.

use eden_client::dx9s_material::{program, vs};
use eden_render::dx9s::vertex::{VertexInputs, VertexUniform};
use eden_render::dx9s::vs::{
    ConstantSource, MAX_VS_UNIFORMS, TranslatedVertex, VertexProgram, VertexTranslateError, VsDest,
    VsFile, VsInput, VsInstruction, VsOp, VsOptions, VsReg, VsSource, mesh_carries,
    translate_vertex,
};

use super::EngineConstants;

/// Why an authored program is not translated.
#[derive(Debug, Clone, PartialEq)]
#[allow(
    dead_code,
    reason = "the fields are the refusal's report, read by the draw path's tally and the tests"
)]
pub enum AuthoredRefusal {
    /// The decoder refused the tokens.
    Decode(vs::VsRefusal),
    /// A `dcl` the mesh does not carry (usage, index).
    Input(u8, u8),
    /// An instruction the translator does not take (`lit`, `dst`), or an
    /// output register it has no varying for (`oPts`).
    Op(usize),
    /// A named constant with no source, or a material one the model's array
    /// does not hold.
    Constant(String),
    /// The translator refused it.
    Translate(VertexTranslateError),
}

/// `D3DDECLUSAGE` values a `dcl` may carry here.
const USAGE_POSITION: u8 = 0;
const USAGE_NORMAL: u8 = 3;
const USAGE_TEXCOORD: u8 = 5;
const USAGE_TANGENT: u8 = 6;
const USAGE_BINORMAL: u8 = 7;
/// A constant word's register count, high half; its register, low half.
const COUNT_SHIFT: u32 = 16;
const REGISTER_MASK: u32 = 0xFFFF;
/// `RastOut` registers: `oPos`, `oFog`.
const RAST_POSITION: u16 = 0;
const RAST_FOG: u16 = 1;

/// `shader` translated for a draw over `inputs`, and the pass block it reads.
///
/// # Errors
///
/// The first [`AuthoredRefusal`].
pub(crate) fn authored_vertex(
    shader: &program::Shader,
    inputs: &VertexInputs,
    engine: &EngineConstants,
    material: &dyn Fn(&str) -> Option<[f32; 4]>,
) -> Result<(VertexUniform, TranslatedVertex), AuthoredRefusal> {
    let decoded = vs::decode(&shader.tokens).map_err(AuthoredRefusal::Decode)?;
    let program = VertexProgram {
        instructions: decoded
            .instructions
            .iter()
            .enumerate()
            .map(|(at, ins)| instruction(at, ins))
            .collect::<Result<_, _>>()?,
        defs: decoded.defs.clone(),
        inputs: decoded
            .inputs
            .iter()
            .map(|input| Ok((input.register, mesh_input(input, inputs)?)))
            .collect::<Result<_, AuthoredRefusal>>()?,
    };
    let mut uniforms = [[0.0_f32; 4]; MAX_VS_UNIFORMS as usize];
    let mut next_uniform: u16 = 0;
    let mut constants = Vec::new();
    for (name, word) in &shader.constants {
        let register = u16::try_from(word & REGISTER_MASK).unwrap_or(u16::MAX);
        let count = u16::try_from(word >> COUNT_SHIFT).unwrap_or(u16::MAX);
        let refuse = || AuthoredRefusal::Constant(name.clone());
        let rows: Vec<ConstantSource> = match name.as_str() {
            "grWorldViewProj" if count <= 4 => (0..count)
                .map(|r| ConstantSource::WorldViewProj(row(r)))
                .collect(),
            "grWorld" if count <= 4 => (0..count).map(|r| ConstantSource::World(row(r))).collect(),
            "grView" if count <= 4 => (0..count).map(|r| ConstantSource::View(row(r))).collect(),
            "grCameraPosition" if count == 1 => vec![ConstantSource::CameraPosition],
            "grHazeHeight" if count == 1 => vec![ConstantSource::HazeHeight],
            "grHazeParams" if count == 1 => vec![ConstantSource::HazeParams],
            "grTime" if count == 1 => vec![ConstantSource::Time],
            n if n.starts_with("grTexTrans") && count <= 2 => {
                let stage: u8 = n["grTexTrans".len()..].parse().map_err(|_| refuse())?;
                (0..count)
                    .map(|r| ConstantSource::TexTrans { stage, row: row(r) })
                    .collect()
            }
            "grModelColor" | "grLightDirDiffuse0" if count == 1 => {
                let value = if name == "grModelColor" {
                    engine.model_colour
                } else {
                    engine.light_dir_diffuse0
                };
                vec![uniform(&mut uniforms, &mut next_uniform, value).ok_or_else(refuse)?]
            }
            n if n.starts_with("gr") => return Err(refuse()),
            _ if count == 1 => {
                let value = material(name).ok_or_else(refuse)?;
                vec![uniform(&mut uniforms, &mut next_uniform, value).ok_or_else(refuse)?]
            }
            _ => return Err(refuse()),
        };
        for (k, source) in (0_u16..).zip(rows) {
            constants.push((register.saturating_add(k), source));
        }
    }
    let translated =
        translate_vertex(&program, &VsOptions { constants }).map_err(AuthoredRefusal::Translate)?;
    Ok((VertexUniform::authored(inputs, uniforms), translated))
}

/// A matrix row index (`count <= 4` was checked).
fn row(r: u16) -> u8 {
    u8::try_from(r).unwrap_or(u8::MAX)
}

/// The next uniform slot, filled with `value`.
fn uniform(
    uniforms: &mut [[f32; 4]; MAX_VS_UNIFORMS as usize],
    next: &mut u16,
    value: [f32; 4],
) -> Option<ConstantSource> {
    let slot = uniforms.get_mut(usize::from(*next))?;
    *slot = value;
    let source = ConstantSource::Uniform(*next);
    *next = next.checked_add(1)?;
    Some(source)
}

/// A `dcl` onto the mesh's input, refused when the mesh lacks it.
#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "the dcl as the program holds it"
)]
fn mesh_input(input: &vs::Input, mesh: &VertexInputs) -> Result<VsInput, AuthoredRefusal> {
    let refuse = || AuthoredRefusal::Input(input.usage, input.usage_index);
    let kind = match (input.usage, input.usage_index) {
        (USAGE_POSITION, 0) => VsInput::Position,
        (USAGE_NORMAL, 0) if mesh.has_normal => VsInput::Normal,
        (USAGE_TEXCOORD, n) if u32::from(n) < mesh.uv_sets => VsInput::TexCoord(n),
        (USAGE_TANGENT, 0) if mesh.has_frame => VsInput::Tangent,
        (USAGE_BINORMAL, 0) if mesh.has_frame => VsInput::Binormal,
        _ => return Err(refuse()),
    };
    if mesh_carries(kind) {
        Ok(kind)
    } else {
        Err(refuse())
    }
}

fn instruction(at: usize, ins: &vs::Instruction) -> Result<VsInstruction, AuthoredRefusal> {
    let op = match ins.op {
        vs::Op::Mov => VsOp::Mov,
        vs::Op::Add => VsOp::Add,
        vs::Op::Sub => VsOp::Sub,
        vs::Op::Mad => VsOp::Mad,
        vs::Op::Mul => VsOp::Mul,
        vs::Op::Rcp => VsOp::Rcp,
        vs::Op::Rsq => VsOp::Rsq,
        vs::Op::Dp3 => VsOp::Dp3,
        vs::Op::Dp4 => VsOp::Dp4,
        vs::Op::Min => VsOp::Min,
        vs::Op::Max => VsOp::Max,
        vs::Op::Slt => VsOp::Slt,
        vs::Op::Sge => VsOp::Sge,
        vs::Op::Exp => VsOp::Exp,
        vs::Op::Log | vs::Op::Logp => VsOp::Log,
        vs::Op::Expp => VsOp::Expp,
        vs::Op::Frc => VsOp::Frc,
        vs::Op::Lrp => VsOp::Lrp,
        vs::Op::Abs => VsOp::Abs,
        vs::Op::Nrm => VsOp::Nrm,
        vs::Op::Lit | vs::Op::Dst => return Err(AuthoredRefusal::Op(at)),
    };
    let reg = |r: vs::Reg| -> Result<VsReg, AuthoredRefusal> {
        let file = match (r.file, r.index) {
            (vs::RegFile::Temp, _) => VsFile::Temp,
            (vs::RegFile::Input, _) => VsFile::Input,
            (vs::RegFile::Const, _) => VsFile::Const,
            (vs::RegFile::RastOut, RAST_POSITION) => VsFile::Position,
            (vs::RegFile::RastOut, RAST_FOG) => VsFile::Fog,
            (vs::RegFile::AttrOut, _) => VsFile::Colour,
            (vs::RegFile::TexCoordOut, _) => VsFile::TexCoord,
            (vs::RegFile::RastOut, _) => return Err(AuthoredRefusal::Op(at)),
        };
        let index = if matches!(file, VsFile::Position | VsFile::Fog) {
            0
        } else {
            r.index
        };
        Ok(VsReg { file, index })
    };
    Ok(VsInstruction {
        op,
        dst: VsDest {
            reg: reg(ins.dst.reg)?,
            mask: ins.dst.mask,
            saturate: ins.dst.saturate,
        },
        src: ins
            .src
            .iter()
            .map(|s| {
                Ok(VsSource {
                    reg: reg(s.reg)?,
                    swizzle: s.swizzle,
                    negate: s.negate,
                })
            })
            .collect::<Result<_, AuthoredRefusal>>()?,
    })
}
