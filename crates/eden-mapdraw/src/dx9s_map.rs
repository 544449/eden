//! A material pass's decoded pixel program, field for field into the
//! renderer's own description (`eden_render::dx9s::Program`), which the DX9S
//! translator turns into SPIR-V.
//!
//! `eden-client` names no `eden-render` type and `eden-render` names no
//! parser type (there is no material seam between them), so the two
//! descriptions meet here, as [`crate::stage_map`] maps
//! `eden_client::part_stages` into `eden_render::StageMaterial`. Every match
//! below is exhaustive: a variant either side gains fails to compile here.
//!
//! What does not cross: [`ps::PixelProgram::phase`] (`ps_1_4`'s `phase` keeps
//! every register; the renderer's program has no phases) and the read masks
//! (the translator records what it reads itself, `Translated`).
//!
//! A program sampling a cube slot binds the model's cube. No `.a = .r` rule
//! on `DXTN` samplers: Eden samples `DXTN` as the client's raw D3D9 `DXT5`.

use eden_client::cull_mode::Cull;
use eden_client::dx9s_material::constants::{
    self, ConstantSource, GR_LIGHT_DIR_DIFFUSE0, GR_MODEL_COLOR,
};
use eden_client::dx9s_material::{Dx9sPass, program, ps, shader_flags, state};
use eden_render::dx9s::cube::CubeId;
use eden_render::dx9s::draw::{Constants, Dx9sMaterial, PASS_NO_COLOUR};

/// `D3DBLEND_ZERO` / `D3DBLEND_ONE`.
const D3DBLEND_ZERO: u32 = 1;
const D3DBLEND_ONE: u32 = 2;
use eden_render::dx9s::vertex::{VertexInputs, VertexRefusal, VertexUniform};
use eden_render::dx9s::{
    Dest, Dialect, File, Instruction, Modifier, Options, PassState, Program, Reg, SamplerKind,
    SamplerState, Source, TexForm, TranslateError, Version, translate,
};
use eden_render::{AlphaTest, AtlasId, Blend, DepthRule, FaceCull, FogTarget};

/// `D3DCMP_LESSEQUAL` / `GREATEREQUAL` / `ALWAYS`: the alpha functions the
/// renderer's [`AlphaTest`] expresses (`ALWAYS` = no test).
const CMP_LESS_EQUAL: u32 = 4;
const CMP_GREATER_EQUAL: u32 = 7;
const CMP_ALWAYS: u32 = 8;
/// `ALPHAREF`'s full scale.
const ALPHA_REF_MAX: f32 = 255.0;

/// Why a pass's state does not map into the renderer's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(
    dead_code,
    reason = "the fields are the refusal's report, read by the draw path's tally and by the tests"
)]
pub enum StateRefusal {
    /// A blend factor pair outside [`Blend::from_d3d`]'s eight.
    Blend(u32, u32),
    /// An alpha function other than `LESSEQUAL` / `GREATEREQUAL` / `ALWAYS`.
    AlphaFunc(u32),
    /// Sampler `#`'s address or filter numbers.
    Sampler(usize),
}

/// `state` as the renderer's pass state.
pub fn pass_state(state: &state::PassState) -> Result<PassState, StateRefusal> {
    let blend = match state.blend {
        None => None,
        Some((src, dst)) => Some(Blend::from_d3d(src, dst).ok_or(StateRefusal::Blend(src, dst))?),
    };
    let alpha_test = match state.alpha_test {
        None | Some((CMP_ALWAYS, _)) => None,
        Some((func @ (CMP_GREATER_EQUAL | CMP_LESS_EQUAL), reference)) => Some(AlphaTest {
            greater_equal: func == CMP_GREATER_EQUAL,
            reference: alpha_reference(reference),
        }),
        Some((func, _)) => return Err(StateRefusal::AlphaFunc(func)),
    };
    let samplers = state
        .samplers
        .iter()
        .enumerate()
        .map(|(s, sampler)| {
            SamplerState::from_d3d(sampler.address, sampler.filter, sampler.anisotropic)
                .ok_or(StateRefusal::Sampler(s))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(PassState {
        blend,
        alpha_test,
        fog: match state.fog {
            state::PassFog::Haze => FogTarget::Haze,
            state::PassFog::Black => FogTarget::Black,
            state::PassFog::Grey => FogTarget::Grey,
            state::PassFog::White => FogTarget::White,
        },
        samplers,
    })
}

/// Why a pass's vertex stage cannot be drawn.
#[derive(Debug, Clone, PartialEq)]
#[allow(
    dead_code,
    reason = "the fields are the refusal's report, read by the draw path's tally and by the tests"
)]
pub enum VertexMapRefusal {
    /// The pass names an AUTHORED vertex program: `dx9s.vert` cannot stand in
    /// for it ([`vertex_block`]).
    AuthoredProgram,
    /// The authored program did not translate ([`authored::authored_vertex`]).
    Authored(authored::AuthoredRefusal),
    /// A stage key or the lighting request.
    Generated(VertexRefusal),
}

/// The pass's vertex stage: its authored program translated, else
/// `dx9s.vert`'s block ([`vertex_block`]).
fn vertex_stage(
    pass: &Dx9sPass,
    (request, colours): (u32, u16),
    facts: &DrawFacts<'_>,
) -> Result<
    (
        VertexUniform,
        Option<eden_render::dx9s::vs::TranslatedVertex>,
    ),
    VertexMapRefusal,
> {
    match pass.vertex.as_ref() {
        Some(shader) => {
            authored::authored_vertex(shader, &facts.vertex, &facts.engine, facts.constant)
                .map(|(block, translated)| (block, Some(translated)))
                .map_err(VertexMapRefusal::Authored)
        }
        None => vertex_block(&pass.pass, request, colours, &facts.vertex).map(|b| (b, None)),
    }
}

/// The pass's `dx9s.vert` block: its stage keys and the lighting `request` (its
/// flags through `eden_client::dx9s_material::shader_flags::lighting_request`)
/// for a program reading `colours`, over the mesh and rig facts in `inputs`.
pub fn vertex_block(
    pass: &program::Pass,
    request: u32,
    colours: u16,
    inputs: &VertexInputs,
) -> Result<VertexUniform, VertexMapRefusal> {
    if pass.vertex_shader.is_some() {
        return Err(VertexMapRefusal::AuthoredProgram);
    }
    VertexUniform::new(&pass.stage_keys, request, colours, inputs)
        .map_err(VertexMapRefusal::Generated)
}

/// The engine constants a draw supplies: the two retail
/// pixel programs name.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EngineConstants {
    /// `grModelColor`: the draw's model colour (opaque white unless an instance
    /// tints it).
    pub model_colour: [f32; 4],
    /// `grLightDirDiffuse0`: directional light 0's colour times its
    /// intensity, `w` 0 (`grLightDirDiffuse.w`).
    pub light_dir_diffuse0: [f32; 4],
}

/// Why a pass's named constants cannot be filled.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(
    dead_code,
    reason = "the fields are the refusal's report, read by the tests and the draw path's tally"
)]
pub enum ConstantRefusal {
    /// An engine constant other than the two retail names (by id).
    Engine(u8),
    /// A material-local constant the model's array does not hold (its
    /// material has no record of that name): the device array's or zero,
    /// which Eden does not read: refused rather than zero-filled.
    Material(String),
    /// Registers past `c31`, or a count other than 1.
    Registers(u16, u16),
}

/// `c0..c31` as the pass's `(name, word)` table fills them; a material-local
/// constant from `material`, the model's constant array
/// (the instance model's shader-constant animation).
///
/// # Errors
///
/// The first [`ConstantRefusal`].
pub fn constants(
    table: &[(String, u32)],
    engine: &EngineConstants,
    material: &dyn Fn(&str) -> Option<[f32; 4]>,
) -> Result<Constants, ConstantRefusal> {
    let mut out: Constants = [[0.0; 4]; eden_render::dx9s::MAX_CONSTANTS as usize];
    for binding in constants::bindings(table) {
        let value = match binding.source {
            ConstantSource::Engine(GR_MODEL_COLOR) => engine.model_colour,
            ConstantSource::Engine(GR_LIGHT_DIR_DIFFUSE0) => engine.light_dir_diffuse0,
            ConstantSource::Engine(id) => return Err(ConstantRefusal::Engine(id)),
            ConstantSource::Material(name) => {
                material(&name).ok_or(ConstantRefusal::Material(name))?
            }
        };
        let slot = (binding.count == 1)
            .then(|| out.get_mut(usize::from(binding.register)))
            .flatten()
            .ok_or(ConstantRefusal::Registers(binding.register, binding.count))?;
        *slot = value;
    }
    Ok(out)
}

/// The constant registers (bit `c#`) a pass fills with the sun's colour
/// (`grLightDirDiffuse0`), which its translated program reads shadowed
/// (`eden_render::dx9s::Options::sun`); none for an authored vertex program,
/// which writes no sun shadow.
fn sun_constants(pass: &Dx9sPass) -> u32 {
    if pass.vertex.is_some() {
        return 0;
    }
    constants::bindings(&pass.constants)
        .iter()
        .filter(|b| b.count == 1 && b.source == ConstantSource::Engine(GR_LIGHT_DIR_DIFFUSE0))
        .fold(0, |mask, b| {
            mask | 1_u32.checked_shl(u32::from(b.register)).unwrap_or(0)
        })
}

/// Whether the daylight of a pass is painted into its textures (a leaf card
/// times its light textures): it covers what is behind it and nothing lights
/// it. A blended pass (sparks, a glow) or one whose textures move (`still`
/// false: lava) is a light itself and keeps its colour at night.
fn paints_light(pass: &Dx9sPass, blend: Option<Blend>, still: bool) -> bool {
    let covers = blend.is_none() || blend == Blend::from_d3d(D3DBLEND_ONE, D3DBLEND_ZERO);
    still
        && covers
        && pass.vertex.is_none()
        && pass.pixel.input_mask == 0
        && sun_constants(pass) == 0
}

/// The constant registers (bit `c#`) a pass fills
/// with `grModelColor`, which a material's colour ramp rewrites per frame
/// (`eden_render::Scene::set_dx9s_model_colour`).
pub fn model_colour_registers(table: &[(String, u32)]) -> u32 {
    constants::bindings(table)
        .iter()
        .filter(|b| b.count == 1 && b.source == ConstantSource::Engine(GR_MODEL_COLOR))
        .fold(0, |mask, b| {
            mask | 1_u32.checked_shl(u32::from(b.register)).unwrap_or(0)
        })
}

/// The material flag that wraps a draw's directionals (`request |= 8`): each
/// goes through `(0.5·N·L + 0.5)²`. A composite player's materials carry it.
pub const MF_WRAP_LIGHTING: u32 = 0x800;

/// The model-material flag that halves a pass's light
/// (`shader_flags::binary_shader_flags` makes the shader's from it).
pub const MF_HALVED_LIGHTING: u32 = 0x4000;

/// The lighting request a pass draws with under material flags `mf`: its flags,
/// halved for a mod2x binary shader (`shader_flags::lighting_request`), and
/// wrapped for a material carrying [`MF_WRAP_LIGHTING`] (material flag `0x800`
/// adds 8 to the request, whatever the shader). `None` where the client asserts
/// on `mf`.
pub fn draw_request(pass_flags: u32, mf: u32) -> Option<u32> {
    let shader = shader_flags::binary_shader_flags(mf)?;
    let request = shader_flags::lighting_request(pass_flags, shader);
    Some(if mf & MF_WRAP_LIGHTING != 0 {
        request | eden_render::dx9s::vertex::LIGHT_WRAP
    } else {
        request
    })
}

/// What a draw supplies besides the material: the mesh and rig facts, the
/// engine constants, the cull, the depth rule, and each texture slot's atlas.
pub struct DrawFacts<'a> {
    pub vertex: VertexInputs,
    pub engine: EngineConstants,
    /// The material's cull (`eden_client::cull_mode::binary` with this pass's
    /// word).
    pub cull: Cull,
    pub depth: DepthRule,
    /// The model material's flags (`mf`): the binary shader's flag word comes
    /// from them (`shader_flags::binary_shader_flags`), with the flags Eden
    /// adds at load ([`MF_WRAP_LIGHTING`], [`MF_HALVED_LIGHTING`]).
    pub material_flags: u32,
    /// A map part none of whose textures move ([`paints_light`]).
    pub still: bool,
    /// A material texture slot's atlas, and whether it is the prop lightmap
    /// plate (`Options::plates`).
    pub texture: &'a dyn Fn(u32) -> (Option<AtlasId>, bool),
    /// A texture slot's uploaded cube for a `dcl_cube` sampler (`None` binds
    /// the client's failed-load placeholder); `None` here refuses every cube
    /// sampler ([`MaterialRefusal::Cube`]).
    pub cube: Option<&'a dyn Fn(u32) -> Option<CubeId>>,
    /// A material-local constant's value by name, from the model's constant
    /// array ([`constants()`]); `None` refuses it.
    pub constant: &'a dyn Fn(&str) -> Option<[f32; 4]>,
}

/// Why a pass cannot be drawn by its translated program.
#[derive(Debug, Clone, PartialEq)]
#[allow(
    dead_code,
    reason = "the fields are the refusal's report, read by the tests and the draw path's tally"
)]
pub enum MaterialRefusal {
    /// The translator refused the program.
    Translate(TranslateError),
    /// The pass's fixed-function state.
    State(StateRefusal),
    /// The vertex stage.
    Vertex(VertexMapRefusal),
    /// A named constant.
    Constant(ConstantRefusal),
    /// Material flags the client asserts on (`shader_flags::MF_INVALID`).
    MaterialFlags(u32),
    /// A cube sampler where the caller has no cubes ([`DrawFacts::cube`]).
    Cube,
}

/// `pass` as the renderer's translated material under `dialect`.
///
/// # Errors
///
/// The first [`MaterialRefusal`]; nothing partial is returned.
pub fn material(
    pass: &Dx9sPass,
    dialect: Dialect,
    facts: &DrawFacts<'_>,
) -> Result<Dx9sMaterial, MaterialRefusal> {
    let mut state = pass_state(&pass.state).map_err(MaterialRefusal::State)?;
    // A colour-masked pass writes depth only: `ZERO / ONE` leaves every colour
    // channel as it was.
    if pass.pass.quality & PASS_NO_COLOUR != 0 {
        state.blend = Blend::from_d3d(D3DBLEND_ZERO, D3DBLEND_ONE);
    }
    let mut source = program(&pass.pixel);
    // Below `ps_2_0` a sampler is a cube where its bound texture is one
    // (D3D9; the model's cube is bound): 208686, the bump rocks'
    // normalisation cube.
    if pass.pixel.version.0 < 2
        && let Some(cube) = facts.cube
    {
        source.samplers = pass
            .state
            .samplers
            .iter()
            .zip(0_u16..)
            .filter(|(sampler, _)| cube(sampler.slot).is_some())
            .map(|(_, s)| (s, SamplerKind::Cube))
            .collect();
    }
    let options = Options {
        dialect,
        projected: pass.state.projected,
        epilogue: state.epilogue(),
        plates: pass
            .state
            .samplers
            .iter()
            .zip(0_u32..)
            .filter(|(sampler, _)| (facts.texture)(sampler.slot).1)
            .fold(0, |mask, (_, s)| mask | 1_u16.checked_shl(s).unwrap_or(0)),
        sun: sun_constants(pass),
        // `dx9s.vert` writes the AO share; an authored
        // vertex program does not.
        ao: pass.vertex.is_none(),
        // Translated without the weather's surfaces; the
        // scene takes each module's surface twin when weather starts
        // (`Translated::with_surface`), so a map with none never pays for
        // the linked code.
        surface: false,
        // `dx9s.vert` writes the air fog's inputs; an
        // authored vertex program does not.
        air: pass.vertex.is_none(),
        painted: paints_light(pass, state.blend, facts.still),
        glow: false,
    };
    let translated = translate(&source, &options).map_err(MaterialRefusal::Translate)?;
    let has_cube = translated
        .samplers
        .iter()
        .any(|&(_, kind)| kind == SamplerKind::Cube);
    if has_cube && facts.cube.is_none() {
        return Err(MaterialRefusal::Cube);
    }
    let request = draw_request(pass.pass.flags, facts.material_flags)
        .ok_or(MaterialRefusal::MaterialFlags(facts.material_flags))?;
    let (vertex, authored) = vertex_stage(pass, (request, translated.colours), facts)
        .map_err(MaterialRefusal::Vertex)?;
    let constants = constants(&pass.constants, &facts.engine, facts.constant)
        .map_err(MaterialRefusal::Constant)?;
    // The sun-shadow caster's alpha. An authored vertex program writes the
    // coordinates itself: no stage key names its UV set.
    let keys: &[u32] = if authored.is_some() {
        &[]
    } else {
        &pass.pass.stage_keys
    };
    let output_alpha = eden_render::dx9s::caster::output_alpha(&source, &options, keys, &constants);
    Ok(Dx9sMaterial {
        translated,
        vertex,
        authored,
        // The caller marks a pass reading the scene copy (`Dx9sMapper`).
        post: false,
        constants,
        model_colour: model_colour_registers(&pass.constants),
        state,
        textures: pass
            .state
            .samplers
            .iter()
            .map(|sampler| (facts.texture)(sampler.slot).0)
            .collect(),
        cubes: pass
            .state
            .samplers
            .iter()
            .map(|sampler| facts.cube.and_then(|cube| cube(sampler.slot)))
            .collect(),
        cull: match facts.cull {
            Cull::None => FaceCull::None,
            Cull::Ccw => FaceCull::Ccw,
            Cull::Cw => FaceCull::Cw,
        },
        depth: facts.depth,
        // The part it is set on says (`Scene::set_dx9s`).
        air: true,
        pass_flags: pass.pass.quality,
        output_alpha,
    })
}

/// `ALPHAREF` (`0..=255`; D3D9 uses the low byte) normalised to `0.0..=1.0`.
fn alpha_reference(reference: u32) -> f32 {
    /// D3D9 reads `ALPHAREF`'s low eight bits.
    const LOW_BYTE: u32 = 0xFF;
    f32::from(u8::try_from(reference & LOW_BYTE).unwrap_or(u8::MAX)) / ALPHA_REF_MAX
}

/// `program` as the renderer's description.
pub fn program(program: &ps::PixelProgram) -> Program {
    let (major, minor) = program.version;
    Program {
        version: Version { major, minor },
        instructions: program.instructions.iter().map(instruction).collect(),
        defs: program.defs.clone(),
        samplers: program
            .samplers
            .iter()
            .map(|&(s, kind)| (s, sampler_kind(kind)))
            .collect(),
    }
}

fn instruction(ins: &ps::Instruction) -> Instruction {
    Instruction {
        op: ins.op,
        dst: Dest {
            reg: reg(ins.dst.reg),
            mask: ins.dst.mask,
            saturate: ins.dst.saturate,
            shift: ins.dst.shift,
        },
        src: ins
            .src
            .iter()
            .map(|s| Source {
                reg: reg(s.reg),
                swizzle: s.swizzle,
                modifier: modifier(s.modifier),
            })
            .collect(),
        co_issue: ins.co_issue,
        tex: tex_form(ins.tex),
    }
}

const fn reg(reg: ps::Reg) -> Reg {
    Reg {
        file: match reg.file {
            ps::RegFile::Temp => File::Temp,
            ps::RegFile::Input => File::Input,
            ps::RegFile::Const => File::Const,
            ps::RegFile::Texture => File::Texture,
            ps::RegFile::ColorOut => File::ColorOut,
            ps::RegFile::Sampler => File::Sampler,
        },
        index: reg.index,
    }
}

const fn modifier(modifier: ps::SrcMod) -> Modifier {
    match modifier {
        ps::SrcMod::None => Modifier::None,
        ps::SrcMod::Negate => Modifier::Negate,
        ps::SrcMod::Bias => Modifier::Bias,
        ps::SrcMod::BiasNegate => Modifier::BiasNegate,
        ps::SrcMod::Sign => Modifier::Sign,
        ps::SrcMod::SignNegate => Modifier::SignNegate,
        ps::SrcMod::Complement => Modifier::Complement,
        ps::SrcMod::X2 => Modifier::X2,
        ps::SrcMod::X2Negate => Modifier::X2Negate,
        ps::SrcMod::Abs => Modifier::Abs,
        ps::SrcMod::AbsNegate => Modifier::AbsNegate,
        ps::SrcMod::DivideZ => Modifier::DivideZ,
        ps::SrcMod::DivideW => Modifier::DivideW,
    }
}

const fn tex_form(form: ps::TexForm) -> TexForm {
    match form {
        ps::TexForm::Plain => TexForm::Plain,
        ps::TexForm::Project => TexForm::Project,
        ps::TexForm::Bias => TexForm::Bias,
    }
}

const fn sampler_kind(kind: ps::SamplerKind) -> SamplerKind {
    match kind {
        ps::SamplerKind::Dim2 => SamplerKind::Dim2,
        ps::SamplerKind::Cube => SamplerKind::Cube,
        ps::SamplerKind::Volume => SamplerKind::Volume,
    }
}

mod authored;
pub mod scene;

#[cfg(test)]
mod picture_tests;
#[cfg(test)]
mod tests;
