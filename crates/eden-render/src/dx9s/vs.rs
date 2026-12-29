//! The DX9S **vertex** translator: a pass's authored Direct3D 9 vertex
//! program (`vs_1_1` / `vs_2_0` tokens) becomes a SPIR-V vertex module that
//! replaces `dx9s.vert` for that pass, beside the translated fragment module
//! (`super::translate`). Retail authored programs draw the refraction (heat
//! haze), bloom and multi-layer passes.
//!
//! # The contract
//!
//! * **Inputs**: the mesh pipeline's vertex input, unchanged
//!   (`mesh::pipeline::vertex_input_state`): a `dcl_position` reads location
//!   0, `dcl_normal` 1, `dcl_texcoord0` 2, `dcl_texcoord1..3` 4..6,
//!   `dcl_tangent` / `dcl_binormal` 7 / 8, each widened to a `vec4` with
//!   Direct3D 9's defaults (`z = 0`, `w = 1`); the vertex group (location 3)
//!   picks the world transform. Anything else is refused.
//! * **Constants**: every `c#` the program reads is a [`ConstantSource`] the
//!   caller names from the pass's constant table, or a `def`. The
//!   transforms are built per vertex from the draw's world transform (the
//!   palette window or the draw record's model, as `dx9s_record.vert` picks
//!   it) and the camera
//!   block, **in Direct3D's clip convention** (`+y` up): the
//!   world-view-projection is `view_proj` with its `y` row negated back, so a
//!   program that maps a clip position to texture space (`x * 0.5 + 0.5 w`,
//!   `y * -0.5 + 0.5 w`) computes the client's numbers, and `oPos.y` is negated
//!   once on the way out for Vulkan.
//! * **Outputs**: exactly `dx9s.vert`'s, so any translated fragment module
//!   pairs with it: `oT0..7` at [`super::TEXCOORD_LOCATION`]`..`, `oD0`/`oD1`
//!   at [`super::COLOUR_LOCATION`] (clamped to `0..=1`, as Direct3D 9 does a
//!   colour output), `oFog.x` at [`super::FOG_LOCATION`] (1 = clear when the
//!   program writes none), the plate weight at [`super::PLATE_LOCATION`] (1).
//!   An output the program does not write is `(0, 0, 0, 1)`.
//!
//! * **Records** (the only form): the draw's and
//!   the pass's values are what `dx9s_record.vert` reads (`super::record`) --
//!   the draw's [`DrawRecord`](super::record::DrawRecord) at
//!   `gl_InstanceIndex`, its pass's row in the pass table (texture transforms
//!   from the row's vertex block, the uniform slots from its `vs_constants`) --
//!   and the pass index goes out flat at [`super::PASS_LOCATION`] for the
//!   record-form fragment stage.
//!
//! Semantics are Direct3D 9's (`rsq` of `|x|`,
//! `log` of `|x|`, `min`/`max` as the compare-select, saturate to `0..=1`).
//!
//! Source: instruction semantics from the Direct3D 9 shader reference.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use rspirv::{
    binary::Assemble,
    dr::{Builder, Operand},
    spirv::{
        AddressingModel, BuiltIn, Capability, Decoration, ExecutionModel, FunctionControl,
        GlslStd450Op, MemoryModel, SelectionControl, StorageClass, Word,
    },
};
use vulkano::shader::{EntryPoint, ShaderModule, ShaderModuleCreateInfo};

use super::record::{
    DRAW_RECORD_SIZE, DRAWS_BINDING, PASS_RECORD_SIZE, PASS_VERTEX_OFFSET,
    PASS_VS_CONSTANTS_OFFSET, PASSES_BINDING, RECORD_SET,
};
use super::{
    COLOUR_LOCATION, FOG_LOCATION, MAX_TEXCOORDS, PASS_LOCATION, PLATE_LOCATION, TEXCOORD_LOCATION,
};
use crate::{device::RenderDevice, error::RenderError};

/// `vs_1_1`'s temporaries, `r0..r11`.
pub const MAX_VS_TEMPS: u16 = 12;
/// The constant registers a program may name (`vs_1_1`'s 96).
pub const MAX_VS_CONSTANTS: u16 = 96;
/// The input registers, `v0..v15`.
pub const MAX_VS_INPUTS: u16 = 16;
/// The per-pass uniform slots ([`ConstantSource::Uniform`]).
pub const MAX_VS_UNIFORMS: u16 = 32;
/// `oD0`, `oD1`.
const COLOUR_OUTPUTS: u16 = 2;

/// SPIR-V 1.0, as the fragment modules.
const SPIRV_VERSION: (u8, u8) = (1, 0);
const ENTRY: &str = "main";
const GLSL_STD_450: &str = "GLSL.std.450";
const VEC4_STRIDE: u32 = 16;
const FULL_MASK: u8 = 0b1111;
const X: u32 = 0;
const Y: u32 = 1;
const Z: u32 = 2;
const W: u32 = 3;
const SECOND: u32 = 4;

// The resources, as `dx9s.vert` declares them (`draw.rs`).
const FRAME_SET: u32 = 0;
const CAMERA_BINDING: u32 = 2;
const PALETTE_SET: u32 = 1;
const PALETTE_BINDING: u32 = 0;
const TEX_TRANS_BINDING: u32 = 5;
/// The camera block's members: `view_proj` (four columns), fog params, fog
/// colour, three view rows, the clock.
const CAMERA_VIEW_PROJ: u32 = 0;
const CAMERA_FOG: u32 = 1;
const CAMERA_VIEW_ROWS: u32 = 3;
const CAMERA_TIME: u32 = 4;
const CAMERA_OFFSETS: [u32; 5] = [0, 64, 80, 96, 144];
const TEX_TRANS_ROWS: u32 = 16;
/// The draw record's members (`record::DrawRecord`): `model` (four columns),
/// two `vec4`s, `pal`, the lamps, the pass index (`uvec4`, `x` read).
const DRAW_MODEL: u32 = 0;
const DRAW_PAL: u32 = 3;
const DRAW_PASS: u32 = 5;
const DRAW_OFFSETS: [u32; 6] = [0, 64, 80, 96, 112, 128];
/// The pass record's members this stage declares (`record::PassRecord`):
/// the vertex block's `tex_trans`, then `vs_constants`.
const RECORD_TEX_TRANS: u32 = 0;
const RECORD_UNIFORMS: u32 = 1;
/// `VertexUniform::tex_trans` in the record: after the keys and config.
const RECORD_TEX_TRANS_OFFSET: u32 = PASS_VERTEX_OFFSET + 48;
/// Rows per palette matrix.
const PALETTE_ROWS: u32 = 3;
/// The mesh's vertex input locations (`mesh::pipeline::vertex_input_state`).
const LOC_POSITION: u32 = 0;
const LOC_NORMAL: u32 = 1;
const LOC_TEXCOORD0: u32 = 2;
const LOC_GROUP: u32 = 3;
const LOC_TEXCOORD1: u32 = 4;
const LOC_TANGENT: u32 = 7;
const LOC_BITANGENT: u32 = 8;
/// Sets 4-5 (`mesh::pipeline::vertex_input_state`).
const LOC_TEXCOORD4: u32 = 9;
/// The mesh's UV sets the vertex input carries.
const MESH_UV_SETS: u8 = 6;

/// A register file, the rasteriser outputs split by register.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum VsFile {
    /// `r#`.
    Temp,
    /// `v#`.
    Input,
    /// `c#`.
    Const,
    /// `oPos`.
    Position,
    /// `oFog`.
    Fog,
    /// `oD#`.
    Colour,
    /// `oT#`.
    TexCoord,
}

/// One register.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VsReg {
    /// Its file.
    pub file: VsFile,
    /// Its number.
    pub index: u16,
}

/// A destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VsDest {
    /// The register.
    pub reg: VsReg,
    /// Write mask, bit 0 = `.x`.
    pub mask: u8,
    /// `_sat`.
    pub saturate: bool,
}

/// A source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VsSource {
    /// The register.
    pub reg: VsReg,
    /// Component `k` reads `swizzle[k]`.
    pub swizzle: [u8; 4],
    /// `-src`.
    pub negate: bool,
}

/// The arithmetic translated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VsOp {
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
    /// `rcp`.
    Rcp,
    /// `rsq`.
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
    /// `exp`.
    Exp,
    /// `log` / `logp`.
    Log,
    /// `expp`.
    Expp,
    /// `frc`.
    Frc,
    /// `lrp`.
    Lrp,
    /// `abs`.
    Abs,
    /// `nrm`.
    Nrm,
}

impl VsOp {
    /// The sources it takes.
    const fn arity(self) -> usize {
        match self {
            Self::Mov
            | Self::Rcp
            | Self::Rsq
            | Self::Exp
            | Self::Log
            | Self::Expp
            | Self::Frc
            | Self::Abs
            | Self::Nrm => 1,
            Self::Mad | Self::Lrp => 3,
            _ => 2,
        }
    }
}

/// One instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VsInstruction {
    /// What.
    pub op: VsOp,
    /// Where.
    pub dst: VsDest,
    /// From.
    pub src: Vec<VsSource>,
}

/// What a `dcl` names, in the mesh's terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VsInput {
    /// `dcl_position0`.
    Position,
    /// `dcl_normal0`.
    Normal,
    /// `dcl_texcoord<n>`: mesh UV set `n`.
    TexCoord(u8),
    /// `dcl_tangent0`.
    Tangent,
    /// `dcl_binormal0`.
    Binormal,
}

/// A decoded vertex program, in this crate's terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VertexProgram {
    /// The instructions.
    pub instructions: Vec<VsInstruction>,
    /// `def c#`: register and words.
    pub defs: Vec<(u16, [u32; 4])>,
    /// `v#` and what it carries.
    pub inputs: Vec<(u16, VsInput)>,
}

/// Where constant register `c#`'s value comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstantSource {
    /// World-view-projection row `n` (`0..4`), Direct3D's clip convention.
    WorldViewProj(u8),
    /// World matrix row `n` (`0..3`; row 3 is `(0, 0, 0, 1)`).
    World(u8),
    /// View matrix row `n` (as `World`).
    View(u8),
    /// The camera position, `w = 1`.
    CameraPosition,
    /// Texture transform `stage`, row `row` (`0..2`): the frame's animated
    /// rows, else the pass's.
    TexTrans {
        /// The stage, `0..8`.
        stage: u8,
        /// The row, `0..2`.
        row: u8,
    },
    /// The haze heights, `(bottom, 1/(2d), 1/d, top/d)`.
    HazeHeight,
    /// The haze distances, `(start, end, 1/(end - start), end/(end - start))`.
    HazeParams,
    /// Seconds on the renderer's clock.
    Time,
    /// Uniform slot `n` of the pass block (a material or engine value the
    /// caller fills).
    Uniform(u16),
}

/// How a program's constants are supplied.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VsOptions {
    /// Each named register's source; a `def` overrides.
    pub constants: Vec<(u16, ConstantSource)>,
}

/// A translated vertex module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslatedVertex {
    words: super::ModuleWords,
}

/// Why a vertex program cannot be translated.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum VertexTranslateError {
    /// A register past its file's range, or a write to a read-only file.
    #[error("instruction {at}: register {file:?}{index} out of range or not writable")]
    Register {
        /// The instruction.
        at: usize,
        /// The file.
        file: VsFile,
        /// The number.
        index: u16,
    },
    /// An input register no `dcl` names.
    #[error("instruction {at}: input v{index} has no declaration")]
    Undeclared {
        /// The instruction.
        at: usize,
        /// The register.
        index: u16,
    },
    /// A constant register with neither a `def` nor a source.
    #[error("instruction {at}: c{index} has no value")]
    Constant {
        /// The instruction.
        at: usize,
        /// The register.
        index: u16,
    },
    /// A constant source out of its range.
    #[error("c{0} names an invalid source")]
    Source(u16),
    /// The source count is not the op's.
    #[error("instruction {at}: {op:?} takes another source count")]
    Operands {
        /// The instruction.
        at: usize,
        /// The op.
        op: VsOp,
    },
    /// `oPos` is never written.
    #[error("the program writes no position")]
    NoPosition,
    /// A builder failure (a translator defect).
    #[error("SPIR-V build: {0}")]
    Build(String),
}

fn built<T>(result: Result<T, rspirv::dr::Error>) -> Result<T, VertexTranslateError> {
    result.map_err(|e| VertexTranslateError::Build(e.to_string()))
}

/// Translates `program` with its constants supplied as `options` says.
///
/// # Errors
///
/// The first [`VertexTranslateError`]; nothing partial is returned.
pub fn translate_vertex(
    program: &VertexProgram,
    options: &VsOptions,
) -> Result<TranslatedVertex, VertexTranslateError> {
    check(program, options)?;
    VsEmitter::run(program, options)
}

impl TranslatedVertex {
    /// The module's words.
    #[must_use]
    pub fn words(&self) -> &[u32] {
        &self.words
    }

    /// [`Self::words`] as a map's key.
    pub(super) const fn module(&self) -> &super::ModuleWords {
        &self.words
    }

    /// The module on `device`, and its vertex entry point.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if vulkano refuses the module or it has no
    /// `main`.
    pub fn entry_point(&self, device: &RenderDevice) -> Result<EntryPoint, RenderError> {
        // SAFETY: `ShaderModule::new` requires SPIR-V valid for the device.
        // These words are runtime-made: only `translate_vertex` constructs a
        // `TranslatedVertex` (`words` is private), after `check` bounded every
        // register; `VsEmitter` writes a closed set of forms — SPIR-V 1.0,
        // `Shader` only, `GLSL.std.450`; fixed declarations (the mesh's
        // inputs, `dx9s.vert`'s outputs and blocks with explicit offsets and
        // strides); one function whose `Function` variables all open its
        // entry block and whose only control flow is one structured
        // selection (the world transform's palette-or-model choice); one
        // `vec4`-typed form per instruction. Vulkan 1.0 / SPIR-V 1.0 with
        // `Shader` alone is at or below every device Eden creates; vulkano
        // still parses the module and checks its capabilities, and a refusal
        // is returned, not unwrapped.
        let module = unsafe {
            ShaderModule::new(
                Arc::clone(device.device()),
                ShaderModuleCreateInfo::new(&self.words),
            )
        }
        .map_err(RenderError::vulkan("create the translated vertex module"))?;
        module
            .entry_point(ENTRY)
            .ok_or_else(|| RenderError::Vulkan {
                context: "find the translated vertex module's entry point",
                source: format!("the module has no `{ENTRY}` entry point").into(),
            })
    }
}

/// Bounds every register and source before anything is emitted.
fn check(program: &VertexProgram, options: &VsOptions) -> Result<(), VertexTranslateError> {
    let defs: BTreeSet<u16> = program.defs.iter().map(|&(c, _)| c).collect();
    let named: HashMap<u16, ConstantSource> = options.constants.iter().copied().collect();
    for (&register, source) in &named {
        let ok = match *source {
            ConstantSource::WorldViewProj(r)
            | ConstantSource::World(r)
            | ConstantSource::View(r) => r < 4,
            ConstantSource::TexTrans { stage, row } => u16::from(stage) < MAX_TEXCOORDS && row < 2,
            ConstantSource::Uniform(n) => n < MAX_VS_UNIFORMS,
            _ => true,
        };
        if !ok || register >= MAX_VS_CONSTANTS {
            return Err(VertexTranslateError::Source(register));
        }
    }
    let inputs: BTreeSet<u16> = program.inputs.iter().map(|&(v, _)| v).collect();
    let mut writes_position = false;
    for (at, ins) in program.instructions.iter().enumerate() {
        if ins.src.len() != ins.op.arity() {
            return Err(VertexTranslateError::Operands { at, op: ins.op });
        }
        for s in &ins.src {
            let reg = s.reg;
            let limit = match reg.file {
                VsFile::Temp => MAX_VS_TEMPS,
                VsFile::Input => {
                    if !inputs.contains(&reg.index) {
                        return Err(VertexTranslateError::Undeclared {
                            at,
                            index: reg.index,
                        });
                    }
                    MAX_VS_INPUTS
                }
                VsFile::Const => {
                    if !defs.contains(&reg.index) && !named.contains_key(&reg.index) {
                        return Err(VertexTranslateError::Constant {
                            at,
                            index: reg.index,
                        });
                    }
                    MAX_VS_CONSTANTS
                }
                // Direct3D 9 forbids reading an output.
                _ => 0,
            };
            if reg.index >= limit {
                return Err(VertexTranslateError::Register {
                    at,
                    file: reg.file,
                    index: reg.index,
                });
            }
        }
        let reg = ins.dst.reg;
        let limit = match reg.file {
            VsFile::Temp => MAX_VS_TEMPS,
            VsFile::Position | VsFile::Fog => 1,
            VsFile::Colour => COLOUR_OUTPUTS,
            VsFile::TexCoord => MAX_TEXCOORDS,
            VsFile::Input | VsFile::Const => 0,
        };
        if reg.index >= limit {
            return Err(VertexTranslateError::Register {
                at,
                file: reg.file,
                index: reg.index,
            });
        }
        writes_position |= reg.file == VsFile::Position;
    }
    if writes_position {
        Ok(())
    } else {
        Err(VertexTranslateError::NoPosition)
    }
}

/// The types the module names.
struct Types {
    void: Word,
    f32: Word,
    u32: Word,
    bool: Word,
    vec2: Word,
    vec3: Word,
    vec4: Word,
    uvec4: Word,
    bvec4: Word,
    fn_vec4: Word,
    uniform_vec4: Word,
}

/// The module's variables.
struct Vars {
    inputs: HashMap<u32, Word>,
    temps: HashMap<u16, Word>,
    /// `oPos`, `oFog`, `oD#`, `oT#` as function variables, copied out last.
    position: Word,
    fog: Word,
    colours: Vec<Word>,
    texcoords: Vec<Word>,
    /// The world transform's three rows.
    world: [Word; 3],
    out_position: Word,
    out_fog: Word,
    out_plate: Word,
    out_colours: Vec<Word>,
    out_texcoords: Vec<Word>,
    camera: Word,
    palette: Word,
    tex_trans: Word,
    /// The draw records, the pass table, `gl_InstanceIndex`, the pass index
    /// output.
    draws: Word,
    passes: Word,
    instance: Word,
    out_pass: Word,
    /// The loaded indices: the draw's record and its pass row.
    draw_at: Word,
    pass_at: Word,
}

struct VsEmitter<'a> {
    b: Builder,
    program: &'a VertexProgram,
    glsl: Word,
    ty: Types,
    floats: HashMap<u32, Word>,
    uints: HashMap<u32, Word>,
    vec4s: HashMap<[u32; 4], Word>,
    defs: HashMap<u16, [u32; 4]>,
    named: HashMap<u16, ConstantSource>,
    /// Constant registers computed so far (straight-line after the prologue,
    /// so the first computation dominates every later read).
    constants: HashMap<u16, Word>,
    /// Input registers loaded and widened.
    input_values: HashMap<u16, Word>,
    vars: Vars,
    at: usize,
}

impl<'a> VsEmitter<'a> {
    fn run(
        program: &'a VertexProgram,
        options: &VsOptions,
    ) -> Result<TranslatedVertex, VertexTranslateError> {
        let mut b = Builder::new();
        b.set_version(SPIRV_VERSION.0, SPIRV_VERSION.1);
        b.capability(Capability::Shader);
        let glsl = b.ext_inst_import(GLSL_STD_450);
        b.memory_model(AddressingModel::Logical, MemoryModel::GLSL450);
        let ty = types(&mut b);
        let vars = declare(&mut b, &ty)?;
        let mut emitter = Self {
            b,
            program,
            glsl,
            ty,
            floats: HashMap::new(),
            uints: HashMap::new(),
            vec4s: HashMap::new(),
            defs: program.defs.iter().copied().collect(),
            named: options.constants.iter().copied().collect(),
            constants: HashMap::new(),
            input_values: HashMap::new(),
            vars,
            at: 0,
        };
        emitter.body()?;
        Ok(TranslatedVertex {
            words: super::ModuleWords::new(emitter.b.module().assemble()),
        })
    }

    fn body(&mut self) -> Result<(), VertexTranslateError> {
        // Every input variable is module scope: declared before the function.
        let group = self.ty.u32;
        self.input_var(LOC_GROUP, group);
        let program = self.program;
        for &(_, kind) in &program.inputs {
            let (location, width) = input_location(kind);
            let ty = if width == 3 {
                self.ty.vec3
            } else {
                self.ty.vec2
            };
            self.input_var(location, ty);
        }
        let fn_type = self.b.type_function(self.ty.void, []);
        let main =
            built(
                self.b
                    .begin_function(self.ty.void, None, FunctionControl::NONE, fn_type),
            )?;
        built(self.b.begin_block(None))?;
        let zero = self.splat(0.0);
        let rest = self.vec4([0.0, 0.0, 0.0, 1.0]);
        let one = self.splat(1.0);
        for r in 0..MAX_VS_TEMPS {
            let var = self
                .b
                .variable(self.ty.fn_vec4, None, StorageClass::Function, Some(zero));
            self.vars.temps.insert(r, var);
        }
        let fn_var = |e: &mut Self, init: Word| {
            e.b.variable(e.ty.fn_vec4, None, StorageClass::Function, Some(init))
        };
        self.vars.position = fn_var(self, rest);
        self.vars.fog = fn_var(self, one);
        self.vars.colours = (0..COLOUR_OUTPUTS).map(|_| fn_var(self, rest)).collect();
        self.vars.texcoords = (0..MAX_TEXCOORDS).map(|_| fn_var(self, rest)).collect();
        self.vars.world = [fn_var(self, zero), fn_var(self, zero), fn_var(self, zero)];
        self.record_indices()?;
        self.world_transform()?;
        for (at, ins) in program.instructions.iter().enumerate() {
            self.at = at;
            let value = self.instruction(ins)?;
            self.write(ins.dst, value)?;
        }
        self.outputs()?;
        built(self.b.ret())?;
        built(self.b.end_function())?;
        let mut interface: Vec<Word> = self.vars.inputs.values().copied().collect();
        interface.extend([
            self.vars.out_position,
            self.vars.out_fog,
            self.vars.out_plate,
        ]);
        interface.extend(self.vars.out_colours.iter().copied());
        interface.extend(self.vars.out_texcoords.iter().copied());
        interface.extend([self.vars.instance, self.vars.out_pass]);
        interface.sort_unstable();
        self.b
            .entry_point(ExecutionModel::Vertex, main, ENTRY, interface);
        Ok(())
    }

    /// `dx9s.vert`'s world transform: the palette window's group rows when
    /// the draw has one (`pc.pal.x > 0`), else `pc.model`'s rows.
    #[allow(
        clippy::indexing_slicing,
        reason = "k, i < PALETTE_ROWS, the length of `vars.world`"
    )]
    fn world_transform(&mut self) -> Result<(), VertexTranslateError> {
        let pal = self.push_pal()?;
        let pal_x = built(self.b.composite_extract(self.ty.u32, None, pal, [X]))?;
        let zero_u = self.uint(0);
        let posed = built(self.b.u_greater_than(self.ty.bool, None, pal_x, zero_u))?;
        let (palette_block, model_block, merge) = (self.b.id(), self.b.id(), self.b.id());
        built(self.b.selection_merge(merge, SelectionControl::NONE))?;
        built(
            self.b
                .branch_conditional(posed, palette_block, model_block, []),
        )?;
        // The palette: `(pal.x - 1 + min(group, last)) * 3`.
        built(self.b.begin_block(Some(palette_block)))?;
        let pal_y = built(self.b.composite_extract(self.ty.u32, None, pal, [Y]))?;
        let one_u = self.uint(1);
        let has_last = built(self.b.u_greater_than(self.ty.bool, None, pal_y, zero_u))?;
        let pal_y_less = built(self.b.i_sub(self.ty.u32, None, pal_y, one_u))?;
        let last = built(
            self.b
                .select(self.ty.u32, None, has_last, pal_y_less, zero_u),
        )?;
        let group_var = self.input_var(LOC_GROUP, self.ty.u32);
        let group = built(self.b.load(self.ty.u32, None, group_var, None, []))?;
        let group = self.gl_typed(self.ty.u32, GlslStd450Op::UMin, &[group, last])?;
        let first = built(self.b.i_sub(self.ty.u32, None, pal_x, one_u))?;
        let window = built(self.b.i_add(self.ty.u32, None, first, group))?;
        let rows = self.uint(PALETTE_ROWS);
        let base = built(self.b.i_mul(self.ty.u32, None, window, rows))?;
        for k in 0..PALETTE_ROWS {
            let offset = self.uint(k);
            let index = built(self.b.i_add(self.ty.u32, None, base, offset))?;
            let row = self.storage_row(self.vars.palette, index)?;
            let var = self.vars.world[usize::try_from(k).unwrap_or(0)];
            built(self.b.store(var, row, None, []))?;
        }
        built(self.b.branch(merge))?;
        // The model matrix: row `i` is component `i` of each column.
        built(self.b.begin_block(Some(model_block)))?;
        let columns = self.push_model()?;
        for i in 0..PALETTE_ROWS {
            let parts = columns
                .iter()
                .map(|&c| built(self.b.composite_extract(self.ty.f32, None, c, [i])))
                .collect::<Result<Vec<_>, _>>()?;
            let row = built(self.b.composite_construct(self.ty.vec4, None, parts))?;
            let var = self.vars.world[usize::try_from(i).unwrap_or(0)];
            built(self.b.store(var, row, None, []))?;
        }
        built(self.b.branch(merge))?;
        built(self.b.begin_block(Some(merge)))?;
        Ok(())
    }

    #[allow(
        clippy::many_single_char_names,
        reason = "the D3D9 operand names: a, b, c sources"
    )]
    fn instruction(&mut self, ins: &VsInstruction) -> Result<Word, VertexTranslateError> {
        let vec4 = self.ty.vec4;
        let bvec4 = self.ty.bvec4;
        let mut src = Vec::with_capacity(ins.src.len());
        for s in &ins.src {
            src.push(self.source(s)?);
        }
        let arg = |k: usize| src.get(k).copied().unwrap_or(0);
        let (a, b, c) = (arg(0), arg(1), arg(2));
        Ok(match ins.op {
            VsOp::Mov => a,
            VsOp::Add => built(self.b.f_add(vec4, None, a, b))?,
            VsOp::Sub => built(self.b.f_sub(vec4, None, a, b))?,
            VsOp::Mul => built(self.b.f_mul(vec4, None, a, b))?,
            VsOp::Mad => {
                let ab = built(self.b.f_mul(vec4, None, a, b))?;
                built(self.b.f_add(vec4, None, ab, c))?
            }
            VsOp::Rcp => {
                let one = self.splat(1.0);
                built(self.b.f_div(vec4, None, one, a))?
            }
            VsOp::Rsq => {
                let a = self.gl(GlslStd450Op::FAbs, &[a])?;
                self.gl(GlslStd450Op::InverseSqrt, &[a])?
            }
            VsOp::Dp3 => {
                let (a3, b3) = (self.xyz(a)?, self.xyz(b)?);
                let dot = built(self.b.dot(self.ty.f32, None, a3, b3))?;
                self.replicate(dot)?
            }
            VsOp::Dp4 => {
                let dot = built(self.b.dot(self.ty.f32, None, a, b))?;
                self.replicate(dot)?
            }
            VsOp::Min | VsOp::Max => {
                let take_a = if ins.op == VsOp::Min {
                    built(self.b.f_ord_less_than(bvec4, None, a, b))?
                } else {
                    built(self.b.f_ord_greater_than_equal(bvec4, None, a, b))?
                };
                built(self.b.select(vec4, None, take_a, a, b))?
            }
            VsOp::Slt | VsOp::Sge => {
                let test = if ins.op == VsOp::Slt {
                    built(self.b.f_ord_less_than(bvec4, None, a, b))?
                } else {
                    built(self.b.f_ord_greater_than_equal(bvec4, None, a, b))?
                };
                let (one, zero) = (self.splat(1.0), self.splat(0.0));
                built(self.b.select(vec4, None, test, one, zero))?
            }
            VsOp::Exp => self.gl(GlslStd450Op::Exp2, &[a])?,
            VsOp::Log => {
                let a = self.gl(GlslStd450Op::FAbs, &[a])?;
                self.gl(GlslStd450Op::Log2, &[a])?
            }
            // `expp`: x = 2^floor(s), y = s - floor(s), z = 2^s, w = 1, on the
            // replicated scalar.
            VsOp::Expp => {
                let s = built(self.b.composite_extract(self.ty.f32, None, a, [X]))?;
                let floor = self.gl_typed(self.ty.f32, GlslStd450Op::Floor, &[s])?;
                let x = self.gl_typed(self.ty.f32, GlslStd450Op::Exp2, &[floor])?;
                let y = built(self.b.f_sub(self.ty.f32, None, s, floor))?;
                let z = self.gl_typed(self.ty.f32, GlslStd450Op::Exp2, &[s])?;
                let w = self.float(1.0);
                built(self.b.composite_construct(vec4, None, [x, y, z, w]))?
            }
            VsOp::Frc => self.gl(GlslStd450Op::Fract, &[a])?,
            VsOp::Lrp => {
                let span = built(self.b.f_sub(vec4, None, b, c))?;
                let scaled = built(self.b.f_mul(vec4, None, a, span))?;
                built(self.b.f_add(vec4, None, scaled, c))?
            }
            VsOp::Abs => self.gl(GlslStd450Op::FAbs, &[a])?,
            VsOp::Nrm => {
                let a3 = self.xyz(a)?;
                let dot = built(self.b.dot(self.ty.f32, None, a3, a3))?;
                let factor = self.gl_typed(self.ty.f32, GlslStd450Op::InverseSqrt, &[dot])?;
                let k = self.replicate(factor)?;
                built(self.b.f_mul(vec4, None, a, k))?
            }
        })
    }

    fn source(&mut self, s: &VsSource) -> Result<Word, VertexTranslateError> {
        let value = self.read(s.reg)?;
        let value = if s.swizzle == [0, 1, 2, 3] {
            value
        } else {
            built(self.b.vector_shuffle(
                self.ty.vec4,
                None,
                value,
                value,
                s.swizzle.map(u32::from),
            ))?
        };
        if s.negate {
            built(self.b.f_negate(self.ty.vec4, None, value))
        } else {
            Ok(value)
        }
    }

    fn read(&mut self, reg: VsReg) -> Result<Word, VertexTranslateError> {
        match reg.file {
            VsFile::Temp => {
                let var = self.temp(reg.index)?;
                built(self.b.load(self.ty.vec4, None, var, None, []))
            }
            VsFile::Input => self.input(reg.index),
            VsFile::Const => self.constant(reg.index),
            _ => Err(VertexTranslateError::Register {
                at: self.at,
                file: reg.file,
                index: reg.index,
            }),
        }
    }

    fn temp(&self, index: u16) -> Result<Word, VertexTranslateError> {
        self.vars
            .temps
            .get(&index)
            .copied()
            .ok_or(VertexTranslateError::Register {
                at: self.at,
                file: VsFile::Temp,
                index,
            })
    }

    /// Input `v#` widened to a `vec4` with Direct3D 9's defaults.
    fn input(&mut self, index: u16) -> Result<Word, VertexTranslateError> {
        if let Some(&held) = self.input_values.get(&index) {
            return Ok(held);
        }
        let kind = self
            .program
            .inputs
            .iter()
            .find(|&&(v, _)| v == index)
            .map(|&(_, kind)| kind)
            .ok_or(VertexTranslateError::Undeclared { at: self.at, index })?;
        let (location, width) = input_location(kind);
        let ty = if width == 3 {
            self.ty.vec3
        } else {
            self.ty.vec2
        };
        let var = self.input_var(location, ty);
        let raw = built(self.b.load(ty, None, var, None, []))?;
        let (zero, one) = (self.float(0.0), self.float(1.0));
        let parts = (0..width)
            .map(|k| built(self.b.composite_extract(self.ty.f32, None, raw, [k])))
            .collect::<Result<Vec<_>, _>>()?;
        let parts: Vec<Word> = match parts.as_slice() {
            [x, y, z] => vec![*x, *y, *z, one],
            [x, y] => vec![*x, *y, zero, one],
            _ => return Err(VertexTranslateError::Undeclared { at: self.at, index }),
        };
        let value = built(self.b.composite_construct(self.ty.vec4, None, parts))?;
        self.input_values.insert(index, value);
        Ok(value)
    }

    /// The input variable at `location` (declared on first use).
    fn input_var(&mut self, location: u32, ty: Word) -> Word {
        if let Some(&var) = self.vars.inputs.get(&location) {
            return var;
        }
        let pointer = self.b.type_pointer(None, StorageClass::Input, ty);
        let var = self.b.variable(pointer, None, StorageClass::Input, None);
        self.b
            .decorate(var, Decoration::Location, [Operand::LiteralBit32(location)]);
        self.vars.inputs.insert(location, var);
        var
    }

    /// Constant `c#`: its `def`, else its source, computed once.
    fn constant(&mut self, index: u16) -> Result<Word, VertexTranslateError> {
        if let Some(&bits) = self.defs.get(&index) {
            return Ok(self.vec4_bits(bits));
        }
        if let Some(&held) = self.constants.get(&index) {
            return Ok(held);
        }
        let source = self
            .named
            .get(&index)
            .copied()
            .ok_or(VertexTranslateError::Constant { at: self.at, index })?;
        let value = self.constant_value(source)?;
        self.constants.insert(index, value);
        Ok(value)
    }

    #[allow(
        clippy::too_many_lines,
        clippy::indexing_slicing,
        clippy::needless_range_loop,
        clippy::arithmetic_side_effects,
        reason = "one arm per constant source; `check` bounds r, stage and row, k < 3 rows of 4"
    )]
    fn constant_value(&mut self, source: ConstantSource) -> Result<Word, VertexTranslateError> {
        let vec4 = self.ty.vec4;
        let w_row = self.vec4([0.0, 0.0, 0.0, 1.0]);
        Ok(match source {
            ConstantSource::World(r) | ConstantSource::View(r) if r >= 3 => w_row,
            ConstantSource::World(r) => {
                let var = self.vars.world[usize::from(r)];
                built(self.b.load(vec4, None, var, None, []))?
            }
            ConstantSource::View(r) => self.camera_view_row(u32::from(r))?,
            ConstantSource::WorldViewProj(r) => {
                // Row `r` of Direct3D's `view_proj`: component `r` of each
                // column, `y` (row 1) negated back from Vulkan's.
                let columns = self.camera_view_proj()?;
                let mut parts = columns
                    .iter()
                    .map(|&c| {
                        built(
                            self.b
                                .composite_extract(self.ty.f32, None, c, [u32::from(r)]),
                        )
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                if r == 1 {
                    for p in &mut parts {
                        *p = built(self.b.f_negate(self.ty.f32, None, *p))?;
                    }
                }
                // (VP * W4) row r = vp.x W0 + vp.y W1 + vp.z W2 + vp.w (0,0,0,1).
                let zero = self.float(0.0);
                let mut acc = built(self.b.composite_construct(
                    vec4,
                    None,
                    [zero, zero, zero, parts[3]],
                ))?;
                for k in 0..3 {
                    let var = self.vars.world[k];
                    let row = built(self.b.load(vec4, None, var, None, []))?;
                    let s = self.replicate(parts[k])?;
                    let term = built(self.b.f_mul(vec4, None, s, row))?;
                    acc = built(self.b.f_add(vec4, None, acc, term))?;
                }
                acc
            }
            ConstantSource::CameraPosition => {
                // The look-at's eye, `-R^T t` (orthonormal rows).
                let mut acc = self.splat(0.0);
                for k in 0..3 {
                    let row = self.camera_view_row(k)?;
                    let t = built(self.b.composite_extract(self.ty.f32, None, row, [W]))?;
                    let t = self.replicate(t)?;
                    let term = built(self.b.f_mul(vec4, None, row, t))?;
                    acc = built(self.b.f_sub(vec4, None, acc, term))?;
                }
                let one = self.float(1.0);
                built(self.b.composite_insert(vec4, None, one, acc, [W]))?
            }
            ConstantSource::TexTrans { stage, row } => {
                let index = u32::from(stage) * 2 + u32::from(row);
                let own = self.pass_row(RECORD_TEX_TRANS, index)?;
                let pal = self.push_pal()?;
                let pal_z = built(self.b.composite_extract(self.ty.u32, None, pal, [Z]))?;
                let zero_u = self.uint(0);
                let animated = built(self.b.u_greater_than(self.ty.bool, None, pal_z, zero_u))?;
                let one_u = self.uint(1);
                let block = built(self.b.i_sub(self.ty.u32, None, pal_z, one_u))?;
                let rows = self.uint(TEX_TRANS_ROWS);
                let first = built(self.b.i_mul(self.ty.u32, None, block, rows))?;
                let offset = self.uint(index);
                let at = built(self.b.i_add(self.ty.u32, None, first, offset))?;
                // Row 0 always exists (`Dx9sPass::frame_buffer`).
                let safe = built(self.b.select(self.ty.u32, None, animated, at, zero_u))?;
                let frame = self.storage_row(self.vars.tex_trans, safe)?;
                // SPIR-V 1.0 selects a vector by a vector condition.
                let animated4 = built(self.b.composite_construct(
                    self.ty.bvec4,
                    None,
                    [animated; 4],
                ))?;
                built(self.b.select(vec4, None, animated4, frame, own))?
            }
            ConstantSource::HazeHeight => {
                // Eden's `fog_params.zw` = (1/d, top/d): H = (bottom, 1/(2d), 1/d,
                // top/d), bottom = (top/d - 1) / (1/d), 0 when unarmed.
                let fog = self.camera_member(CAMERA_FOG)?;
                let z = built(self.b.composite_extract(self.ty.f32, None, fog, [Z]))?;
                let w = built(self.b.composite_extract(self.ty.f32, None, fog, [W]))?;
                let one = self.float(1.0);
                let zero = self.float(0.0);
                let half = self.float(0.5);
                let armed = built(self.b.f_ord_not_equal(self.ty.bool, None, z, zero))?;
                let w_less = built(self.b.f_sub(self.ty.f32, None, w, one))?;
                let bottom = built(self.b.f_div(self.ty.f32, None, w_less, z))?;
                let bottom = built(self.b.select(self.ty.f32, None, armed, bottom, zero))?;
                let half_z = built(self.b.f_mul(self.ty.f32, None, half, z))?;
                built(
                    self.b
                        .composite_construct(vec4, None, [bottom, half_z, z, w]),
                )?
            }
            ConstantSource::HazeParams => {
                // Eden's `fog_params.xy` = (A, B), f = z A + B: P = (start, end,
                // -A, B), start = (1 - B) / A, end = -B / A (0, 0 when off).
                let fog = self.camera_member(CAMERA_FOG)?;
                let a = built(self.b.composite_extract(self.ty.f32, None, fog, [X]))?;
                let b = built(self.b.composite_extract(self.ty.f32, None, fog, [Y]))?;
                let one = self.float(1.0);
                let zero = self.float(0.0);
                let on = built(self.b.f_ord_not_equal(self.ty.bool, None, a, zero))?;
                let one_less = built(self.b.f_sub(self.ty.f32, None, one, b))?;
                let start = built(self.b.f_div(self.ty.f32, None, one_less, a))?;
                let start = built(self.b.select(self.ty.f32, None, on, start, zero))?;
                let neg_b = built(self.b.f_negate(self.ty.f32, None, b))?;
                let end = built(self.b.f_div(self.ty.f32, None, neg_b, a))?;
                let end = built(self.b.select(self.ty.f32, None, on, end, zero))?;
                let neg_a = built(self.b.f_negate(self.ty.f32, None, a))?;
                built(
                    self.b
                        .composite_construct(vec4, None, [start, end, neg_a, b]),
                )?
            }
            ConstantSource::Time => {
                let time = self.camera_member(CAMERA_TIME)?;
                let t = built(self.b.composite_extract(self.ty.f32, None, time, [X]))?;
                self.replicate(t)?
            }
            ConstantSource::Uniform(n) => self.pass_row(RECORD_UNIFORMS, u32::from(n))?,
        })
    }

    fn camera_member(&mut self, member: u32) -> Result<Word, VertexTranslateError> {
        let m = self.uint(member);
        let pointer =
            built(
                self.b
                    .access_chain(self.ty.uniform_vec4, None, self.vars.camera, [m]),
            )?;
        built(self.b.load(self.ty.vec4, None, pointer, None, []))
    }

    fn camera_view_row(&mut self, row: u32) -> Result<Word, VertexTranslateError> {
        let (m, k) = (self.uint(CAMERA_VIEW_ROWS), self.uint(row));
        let pointer =
            built(
                self.b
                    .access_chain(self.ty.uniform_vec4, None, self.vars.camera, [m, k]),
            )?;
        built(self.b.load(self.ty.vec4, None, pointer, None, []))
    }

    fn camera_view_proj(&mut self) -> Result<[Word; 4], VertexTranslateError> {
        let mut out = [0; 4];
        for (k, slot) in (0..4).zip(out.iter_mut()) {
            let (m, c) = (self.uint(CAMERA_VIEW_PROJ), self.uint(k));
            let pointer =
                built(
                    self.b
                        .access_chain(self.ty.uniform_vec4, None, self.vars.camera, [m, c]),
                )?;
            *slot = built(self.b.load(self.ty.vec4, None, pointer, None, []))?;
        }
        Ok(out)
    }

    /// Row `row` of this draw's pass row's member `member`
    /// (`RECORD_TEX_TRANS` / `RECORD_UNIFORMS`).
    fn pass_row(&mut self, member: u32, row: u32) -> Result<Word, VertexTranslateError> {
        let (zero, m, k) = (self.uint(0), self.uint(member), self.uint(row));
        let pointer = built(self.b.access_chain(
            self.ty.uniform_vec4,
            None,
            self.vars.passes,
            [zero, self.vars.pass_at, m, k],
        ))?;
        built(self.b.load(self.ty.vec4, None, pointer, None, []))
    }

    /// `gl_InstanceIndex` (the draw's record) and that record's pass row,
    /// loaded once in the entry block.
    fn record_indices(&mut self) -> Result<(), VertexTranslateError> {
        let draw_at = built(self.b.load(self.ty.u32, None, self.vars.instance, None, []))?;
        self.vars.draw_at = draw_at;
        let (zero, m) = (self.uint(0), self.uint(DRAW_PASS));
        let uniform_u32 = self
            .b
            .type_pointer(None, StorageClass::Uniform, self.ty.u32);
        let pointer = built(self.b.access_chain(
            uniform_u32,
            None,
            self.vars.draws,
            [zero, draw_at, m, zero],
        ))?;
        self.vars.pass_at = built(self.b.load(self.ty.u32, None, pointer, None, []))?;
        Ok(())
    }

    /// The draw record's member `member` (`DRAW_*`) of type `pointee`,
    /// column `column` for the model.
    fn draw_member(
        &mut self,
        pointee: Word,
        member: u32,
        column: Option<u32>,
    ) -> Result<Word, VertexTranslateError> {
        let ty = self.b.type_pointer(None, StorageClass::Uniform, pointee);
        let mut indices = vec![self.uint(0), self.vars.draw_at, self.uint(member)];
        indices.extend(column.map(|c| self.uint(c)));
        built(self.b.access_chain(ty, None, self.vars.draws, indices))
    }

    fn storage_row(&mut self, block: Word, index: Word) -> Result<Word, VertexTranslateError> {
        let m = self.uint(0);
        let pointer = built(
            self.b
                .access_chain(self.ty.uniform_vec4, None, block, [m, index]),
        )?;
        built(self.b.load(self.ty.vec4, None, pointer, None, []))
    }

    fn push_pal(&mut self) -> Result<Word, VertexTranslateError> {
        let pointer = self.draw_member(self.ty.uvec4, DRAW_PAL, None)?;
        built(self.b.load(self.ty.uvec4, None, pointer, None, []))
    }

    fn push_model(&mut self) -> Result<[Word; 4], VertexTranslateError> {
        let mut out = [0; 4];
        for (k, slot) in (0..4).zip(out.iter_mut()) {
            let pointer = self.draw_member(self.ty.vec4, DRAW_MODEL, Some(k))?;
            *slot = built(self.b.load(self.ty.vec4, None, pointer, None, []))?;
        }
        Ok(out)
    }

    /// The masked write, saturate first.
    fn write(&mut self, dst: VsDest, value: Word) -> Result<(), VertexTranslateError> {
        let vec4 = self.ty.vec4;
        let mut v = value;
        if dst.saturate {
            let (zero, one) = (self.splat(0.0), self.splat(1.0));
            v = self.gl(GlslStd450Op::NClamp, &[v, zero, one])?;
        }
        let index = usize::from(dst.reg.index);
        let var = match dst.reg.file {
            VsFile::Temp => self.temp(dst.reg.index)?,
            VsFile::Position => self.vars.position,
            VsFile::Fog => self.vars.fog,
            VsFile::Colour => {
                *self
                    .vars
                    .colours
                    .get(index)
                    .ok_or(VertexTranslateError::Register {
                        at: self.at,
                        file: dst.reg.file,
                        index: dst.reg.index,
                    })?
            }
            VsFile::TexCoord => {
                *self
                    .vars
                    .texcoords
                    .get(index)
                    .ok_or(VertexTranslateError::Register {
                        at: self.at,
                        file: dst.reg.file,
                        index: dst.reg.index,
                    })?
            }
            VsFile::Input | VsFile::Const => {
                return Err(VertexTranslateError::Register {
                    at: self.at,
                    file: dst.reg.file,
                    index: dst.reg.index,
                });
            }
        };
        if dst.mask != FULL_MASK {
            let old = built(self.b.load(vec4, None, var, None, []))?;
            let pick = [X, Y, Z, W].map(|i| {
                if dst.mask >> i & 1 != 0 {
                    SECOND | i
                } else {
                    i
                }
            });
            v = built(self.b.vector_shuffle(vec4, None, old, v, pick))?;
        }
        built(self.b.store(var, v, None, []))
    }

    /// Copies the function outputs to the interface: `oPos` with `y`
    /// negated for Vulkan, the colours clamped, `oFog.x`, the plate weight.
    #[allow(
        clippy::indexing_slicing,
        reason = "k below the counts the vars were declared with"
    )]
    fn outputs(&mut self) -> Result<(), VertexTranslateError> {
        let vec4 = self.ty.vec4;
        let position = built(self.b.load(vec4, None, self.vars.position, None, []))?;
        let y = built(self.b.composite_extract(self.ty.f32, None, position, [Y]))?;
        let y = built(self.b.f_negate(self.ty.f32, None, y))?;
        let position = built(self.b.composite_insert(vec4, None, y, position, [Y]))?;
        built(self.b.store(self.vars.out_position, position, None, []))?;
        let (zero, one) = (self.splat(0.0), self.splat(1.0));
        for k in 0..usize::from(COLOUR_OUTPUTS) {
            let (from, to) = (self.vars.colours[k], self.vars.out_colours[k]);
            let value = built(self.b.load(vec4, None, from, None, []))?;
            let value = self.gl(GlslStd450Op::NClamp, &[value, zero, one])?;
            built(self.b.store(to, value, None, []))?;
        }
        for k in 0..usize::from(MAX_TEXCOORDS) {
            let (from, to) = (self.vars.texcoords[k], self.vars.out_texcoords[k]);
            let value = built(self.b.load(vec4, None, from, None, []))?;
            built(self.b.store(to, value, None, []))?;
        }
        let fog = built(self.b.load(vec4, None, self.vars.fog, None, []))?;
        let fog = built(self.b.composite_extract(self.ty.f32, None, fog, [X]))?;
        built(self.b.store(self.vars.out_fog, fog, None, []))?;
        let plate = self.float(1.0);
        built(self.b.store(self.vars.out_plate, plate, None, []))?;
        built(
            self.b
                .store(self.vars.out_pass, self.vars.pass_at, None, []),
        )?;
        Ok(())
    }

    // --------------------------------------------------------------- helpers

    fn gl(&mut self, op: GlslStd450Op, args: &[Word]) -> Result<Word, VertexTranslateError> {
        self.gl_typed(self.ty.vec4, op, args)
    }

    fn gl_typed(
        &mut self,
        ty: Word,
        op: GlslStd450Op,
        args: &[Word],
    ) -> Result<Word, VertexTranslateError> {
        built(self.b.ext_inst(
            ty,
            None,
            self.glsl,
            op as u32,
            args.iter().map(|&a| Operand::IdRef(a)),
        ))
    }

    fn xyz(&mut self, v: Word) -> Result<Word, VertexTranslateError> {
        built(self.b.vector_shuffle(self.ty.vec3, None, v, v, [X, Y, Z]))
    }

    fn replicate(&mut self, scalar: Word) -> Result<Word, VertexTranslateError> {
        built(self.b.composite_construct(self.ty.vec4, None, [scalar; 4]))
    }

    fn float(&mut self, value: f32) -> Word {
        let bits = value.to_bits();
        if let Some(&id) = self.floats.get(&bits) {
            return id;
        }
        let id = self.b.constant_bit32(self.ty.f32, bits);
        self.floats.insert(bits, id);
        id
    }

    fn uint(&mut self, value: u32) -> Word {
        if let Some(&id) = self.uints.get(&value) {
            return id;
        }
        let id = self.b.constant_bit32(self.ty.u32, value);
        self.uints.insert(value, id);
        id
    }

    fn splat(&mut self, value: f32) -> Word {
        self.vec4_bits([value.to_bits(); 4])
    }

    fn vec4(&mut self, value: [f32; 4]) -> Word {
        self.vec4_bits(value.map(f32::to_bits))
    }

    fn vec4_bits(&mut self, bits: [u32; 4]) -> Word {
        if let Some(&id) = self.vec4s.get(&bits) {
            return id;
        }
        let parts = bits.map(|b| self.float(f32::from_bits(b)));
        let id = self.b.constant_composite(self.ty.vec4, parts);
        self.vec4s.insert(bits, id);
        id
    }
}

/// The mesh location and width (3 or 2 floats) an input reads.
#[allow(
    clippy::arithmetic_side_effects,
    reason = "n is 1..=3 or ≥ 4 in its arm; locations are small constants"
)]
const fn input_location(kind: VsInput) -> (u32, u32) {
    match kind {
        VsInput::Position => (LOC_POSITION, 3),
        VsInput::Normal => (LOC_NORMAL, 3),
        VsInput::TexCoord(0) => (LOC_TEXCOORD0, 2),
        VsInput::TexCoord(n @ 1..=3) => (LOC_TEXCOORD1 + n as u32 - 1, 2),
        VsInput::TexCoord(n) => (LOC_TEXCOORD4 + n as u32 - 4, 2),
        VsInput::Tangent => (LOC_TANGENT, 3),
        VsInput::Binormal => (LOC_BITANGENT, 3),
    }
}

/// Whether the mesh's vertex input carries `kind`'s location.
#[must_use]
pub const fn mesh_carries(kind: VsInput) -> bool {
    match kind {
        VsInput::TexCoord(n) => n < MESH_UV_SETS,
        _ => true,
    }
}

#[allow(
    clippy::similar_names,
    reason = "the SPIR-V type names vec4 / uvec4 / bvec4"
)]
fn types(b: &mut Builder) -> Types {
    const BITS: u32 = 32;
    // No FP-encoding operand: plain IEEE-754 `OpTypeFloat 32`.
    let f32 = b.type_float(BITS, None);
    let u32 = b.type_int(BITS, 0);
    let bool = b.type_bool();
    let vec4 = b.type_vector(f32, 4);
    let uvec4 = b.type_vector(u32, 4);
    Types {
        void: b.type_void(),
        f32,
        u32,
        bool,
        vec2: b.type_vector(f32, 2),
        vec3: b.type_vector(f32, 3),
        vec4,
        uvec4,
        bvec4: b.type_vector(bool, 4),
        fn_vec4: b.type_pointer(None, StorageClass::Function, vec4),
        uniform_vec4: b.type_pointer(None, StorageClass::Uniform, vec4),
    }
}

/// A `vec4[n]` array type with a 16-byte stride (`n == 0`: runtime-sized).
fn vec4_array(b: &mut Builder, ty: &Types, n: u32) -> Word {
    let array = if n == 0 {
        b.type_runtime_array(ty.vec4)
    } else {
        let length = b.constant_bit32(ty.u32, n);
        b.type_array(ty.vec4, length)
    };
    b.decorate(
        array,
        Decoration::ArrayStride,
        [Operand::LiteralBit32(VEC4_STRIDE)],
    );
    array
}

/// A block type of `members` at `offsets` and its pointer type. Decorated
/// once: the builder hands back one id for identical types, so a second
/// block of the same shape must reuse this pointer ([`bound`]).
fn block_pointer(
    b: &mut Builder,
    (members, offsets): (&[Word], &[u32]),
    (storage, kind): (StorageClass, Decoration),
    read_only: bool,
) -> Word {
    let st = b.type_struct(members.iter().copied());
    b.decorate(st, kind, []);
    for (k, &offset) in (0_u32..).zip(offsets) {
        b.member_decorate(st, k, Decoration::Offset, [Operand::LiteralBit32(offset)]);
        if read_only {
            b.member_decorate(st, k, Decoration::NonWritable, []);
        }
    }
    b.type_pointer(None, storage, st)
}

/// A variable of block `pointer`, bound at (`set`, `binding`).
fn bound(
    b: &mut Builder,
    (pointer, storage): (Word, StorageClass),
    binding: Option<(u32, u32)>,
) -> Word {
    let var = b.variable(pointer, None, storage, None);
    if let Some((set, binding)) = binding {
        b.decorate(var, Decoration::DescriptorSet, [Operand::LiteralBit32(set)]);
        b.decorate(var, Decoration::Binding, [Operand::LiteralBit32(binding)]);
    }
    var
}

/// The module's interface and resources.
#[allow(
    clippy::too_many_lines,
    clippy::unnecessary_wraps,
    clippy::arithmetic_side_effects,
    reason = "one declaration per record input; the translator's Result shape; locations are small constants"
)]
fn declare(b: &mut Builder, ty: &Types) -> Result<Vars, VertexTranslateError> {
    let output = |b: &mut Builder, t: Word, location: Option<u32>| {
        let pointer = b.type_pointer(None, StorageClass::Output, t);
        let var = b.variable(pointer, None, StorageClass::Output, None);
        match location {
            Some(l) => b.decorate(var, Decoration::Location, [Operand::LiteralBit32(l)]),
            None => b.decorate(
                var,
                Decoration::BuiltIn,
                [Operand::BuiltIn(BuiltIn::Position)],
            ),
        }
        var
    };
    let out_position = output(b, ty.vec4, None);
    let out_texcoords = (0..u32::from(MAX_TEXCOORDS))
        .map(|k| output(b, ty.vec4, Some(TEXCOORD_LOCATION + k)))
        .collect();
    let out_colours = (0..u32::from(COLOUR_OUTPUTS))
        .map(|k| output(b, ty.vec4, Some(COLOUR_LOCATION + k)))
        .collect();
    let out_fog = output(b, ty.f32, Some(FOG_LOCATION));
    let out_plate = output(b, ty.f32, Some(PLATE_LOCATION));
    // Each array shape once (the builder dedups types; a decoration twice is
    // invalid): four columns or rows, three rows, the transform rows, the
    // uniform slots, the runtime rows.
    let four = vec4_array(b, ty, 4);
    let three = vec4_array(b, ty, 3);
    let trans = vec4_array(b, ty, TEX_TRANS_ROWS);
    let uniforms = vec4_array(b, ty, u32::from(MAX_VS_UNIFORMS));
    let rows = vec4_array(b, ty, 0);
    let uniform = StorageClass::Uniform;
    let camera_ptr = block_pointer(
        b,
        (&[four, ty.vec4, ty.vec4, three, ty.vec4], &CAMERA_OFFSETS),
        (uniform, Decoration::Block),
        false,
    );
    let camera = bound(b, (camera_ptr, uniform), Some((FRAME_SET, CAMERA_BINDING)));
    // The palette and the texture-transform rows share one block type.
    let rows_ptr = block_pointer(b, (&[rows], &[0]), (uniform, Decoration::BufferBlock), true);
    let palette = bound(b, (rows_ptr, uniform), Some((PALETTE_SET, PALETTE_BINDING)));
    let tex_trans = bound(
        b,
        (rows_ptr, uniform),
        Some((PALETTE_SET, TEX_TRANS_BINDING)),
    );
    // A runtime array of `record` structs at `stride`, in a read-only
    // storage block at (`set`, `binding`).
    let table = |b: &mut Builder, (members, offsets): (&[Word], &[u32]), stride, at| {
        let record = b.type_struct(members.iter().copied());
        for (k, &offset) in (0_u32..).zip(offsets) {
            b.member_decorate(
                record,
                k,
                Decoration::Offset,
                [Operand::LiteralBit32(offset)],
            );
        }
        let array = b.type_runtime_array(record);
        b.decorate(
            array,
            Decoration::ArrayStride,
            [Operand::LiteralBit32(stride)],
        );
        let block = block_pointer(
            b,
            (&[array], &[0]),
            (uniform, Decoration::BufferBlock),
            true,
        );
        bound(b, (block, uniform), Some(at))
    };
    let u = ty.uvec4;
    let draws = table(
        b,
        (&[four, ty.vec4, ty.vec4, u, u, u], &DRAW_OFFSETS),
        DRAW_RECORD_SIZE,
        (PALETTE_SET, DRAWS_BINDING),
    );
    let passes = table(
        b,
        (
            &[trans, uniforms],
            &[RECORD_TEX_TRANS_OFFSET, PASS_VS_CONSTANTS_OFFSET],
        ),
        PASS_RECORD_SIZE,
        (RECORD_SET, PASSES_BINDING),
    );
    let input = b.type_pointer(None, StorageClass::Input, ty.u32);
    let instance = b.variable(input, None, StorageClass::Input, None);
    b.decorate(
        instance,
        Decoration::BuiltIn,
        [Operand::BuiltIn(BuiltIn::InstanceIndex)],
    );
    let out_pass = output(b, ty.u32, Some(PASS_LOCATION));
    b.decorate(out_pass, Decoration::Flat, []);
    Ok(Vars {
        inputs: HashMap::new(),
        temps: HashMap::new(),
        position: 0,
        fog: 0,
        colours: Vec::new(),
        texcoords: Vec::new(),
        world: [0; 3],
        out_position,
        out_fog,
        out_plate,
        out_colours,
        out_texcoords,
        camera,
        palette,
        tex_trans,
        draws,
        passes,
        instance,
        out_pass,
        draw_at: 0,
        pass_at: 0,
    })
}
