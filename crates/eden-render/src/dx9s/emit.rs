//! The SPIR-V writer behind [`super::translate`]: one pass that checks every
//! operand and records what the program touches, one that declares exactly
//! that, and one that emits the instructions.
//!
//! Every register is a `vec4`. A source is loaded, swizzled
//! (`OpVectorShuffle`) and modified; an instruction computes a `vec4` per
//! component (`dp3`/`dp4` replicate a scalar); the destination applies the
//! shift and saturate (by dialect) and writes only its masked components.
//! The colour then passes the [`Epilogue`] (alpha test, fog) on its way out.
//!
//! The per-instruction rules: Direct3D 9's definitions for [`Dialect::D3d9`], the client's GLSL
//! forms for [`Dialect::ClientGlsl`].

mod declare;
mod epilogue;
mod instructions;
mod link;
mod registers;
mod scan;
mod texture;

use crate::dx9s::{Dest, Options, Program, SamplerKind, TranslateError, Translated};
use link::{LightVars, SurfaceVars};
use rspirv::binary::Assemble;
use rspirv::dr::Builder;
use rspirv::spirv::{
    AddressingModel, Capability, ExecutionMode, ExecutionModel, FunctionControl, MemoryModel,
    SelectionControl, StorageClass, Word,
};
use scan::scan;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// SPIR-V 1.0: what every Vulkan 1.0 device takes.
const SPIRV_VERSION: (u8, u8) = (1, 0);

/// The fragment entry point's name.
pub(super) const ENTRY: &str = "main";

/// The extended instruction set the arithmetic uses.
const GLSL_STD_450: &str = "GLSL.std.450";

/// A `vec4` uniform array's stride (std140).
const VEC4_STRIDE: u32 = 16;

/// The output colour's location.
const OUTPUT_LOCATION: u32 = 0;

/// The location of how deep it is ([`Options::glow`]).
const DEEP_LOCATION: u32 = 1;

/// Write mask `.xyzw`.
const FULL_MASK: u8 = 0b1111;

/// Write mask bit `.w`.
const W_BIT: u8 = 0b1000;

/// Component indices.
const X: u32 = 0;

const Y: u32 = 1;

const Z: u32 = 2;

const W: u32 = 3;

/// `OpVectorShuffle`'s first index into its second vector.
const SECOND: u32 = 4;

/// `cnd`'s and the bias modifiers' half.
const HALF: f32 = 0.5;

/// `_bx2`'s and `_x2`'s factor.
const SIGNED_SCALE: f32 = 2.0;

/// Vector widths.
const VEC2: u32 = 2;

const VEC3: u32 = 3;

const VEC4: u32 = 4;

/// `OpTypeImage` operands: not a depth image, not arrayed, single-sampled,
/// used with a sampler.
const NOT_DEPTH: u32 = 0;

const NOT_ARRAYED: u32 = 0;

const SINGLE_SAMPLE: u32 = 0;

const WITH_SAMPLER: u32 = 1;

/// `OpTypeInt` signedness: unsigned.
const UNSIGNED: u32 = 0;

/// The pass table block's one member (the records), and a
/// record's members ([`super::record::PassRecord`]).
const TABLE_MEMBER: u32 = 0;

const RECORD_CONSTANTS: u32 = 0;

const RECORD_IMAGES: u32 = 1;

const RECORD_SAMPLERS: u32 = 2;

/// The descriptor-indexing extension a SPIR-V 1.0 module names for the
/// record form's arrays.
const DESCRIPTOR_INDEXING: &str = "SPV_EXT_descriptor_indexing";

/// The render-state block's members: the haze colour, at offset 0, and
/// the air fog's colour and light (`draw::RenderStateBlock`).
const FOG_COLOUR_MEMBER: u32 = 0;

const FOG_COLOUR_OFFSET: u32 = 0;

const AIR_COLOUR_MEMBER: u32 = 1;

const AIR_SUN_MEMBER: u32 = 2;

/// What the haze goes over to far away, and the depth terms it does it by.
const FOG_FAR_MEMBER: u32 = 3;

const FOG_DEPTH_MEMBER: u32 = 4;

/// `air_fog.glsl` `air_volume_at`'s `at`.
const AIR_VOLUME_MEMBER: u32 = 5;

/// A `vec3, vec4` shuffle's index of the `vec4`'s `.w`.
const SECOND_AFTER_VEC3_W: u32 = VEC3 + W;

/// `ps_1_x`'s colour register, `r0`.
const COLOUR_TEMP: u16 = 0;

/// A destination value, computed but not yet written.
struct Pending {
    dst: Dest,
    value: Word,
}

/// The types the module names.
struct Types {
    void: Word,
    f32: Word,
    vec2: Word,
    vec3: Word,
    vec4: Word,
    bool: Word,
    bvec3: Word,
    bvec4: Word,
    fn_vec4: Word,
    in_f32: Word,
    in_vec4: Word,
    out_vec4: Word,
    uniform_vec4: Word,
    u32: Word,
    /// The record form's pass index input and table words.
    in_u32: Word,
    uniform_u32: Word,
}

/// A declared sampler: its kind's image array (`image` the element type).
#[derive(Clone, Copy)]
struct SamplerVar {
    var: Word,
    sampled: Word,
    kind: SamplerKind,
    image: Word,
}

/// What the program touches (pass 1).
#[derive(Default)]
struct Usage {
    temps: BTreeSet<u16>,
    /// `ps_1_0`..`1_3` texture registers (read-write).
    texture_regs: BTreeSet<u16>,
    texcoords: BTreeSet<u16>,
    colours: BTreeSet<u16>,
    constants: BTreeSet<u16>,
    samplers: BTreeMap<u16, SamplerKind>,
    writes_colour_out: bool,
}

/// The module's variables (pass 2), by register number in order: what walks
/// them writes the same module each time, and the pipeline cache knows it.
#[derive(Default)]
struct Vars {
    temps: BTreeMap<u16, Word>,
    texture_regs: BTreeMap<u16, Word>,
    texcoords: BTreeMap<u16, Word>,
    colours: BTreeMap<u16, Word>,
    samplers: BTreeMap<u16, SamplerVar>,
    colour_out: Option<Word>,
    output: Word,
    /// How deep the colour is and `gl_FragCoord` ([`Options::glow`]).
    glow: Option<[Word; 2]>,
    /// `gl_FragCoord` for the haze, where [`Self::glow`] declares none.
    place: Option<Word>,
    /// The epilogue's fog factor input.
    fog: Option<Word>,
    /// The plate weight input ([`Options::plates`]).
    plate: Option<Word>,
    /// The input at [`SUN_LOCATION`].
    sun: Option<Word>,
    /// The painted light's input ([`Options::painted`]).
    painted: Option<Word>,
    /// The sun's shadow and the screen AO: their inputs and the linked library.
    light: Option<LightVars>,
    /// The weather's surfaces ([`Options::surface`]): the linked library.
    surface: Option<SurfaceVars>,
    /// The colour inputs as the program reads them, after the shadow and the AO.
    colour_values: BTreeMap<u16, Word>,
    /// The epilogue's render-state block (the haze colour).
    render_state: Option<Word>,
    /// The air fog's glow input (`v_surface_normal.w`,
    /// [`SURFACE_LOCATION`] + 1), when the light library did not declare it.
    air_glow: Option<Word>,
    /// The record form: the pass index input, its value (loaded
    /// at the top of `main`), the pass table, `sampler[]`.
    pass_input: Option<Word>,
    pass: Option<Word>,
    table: Option<Word>,
    sampler_array: Option<Word>,
}

pub(super) struct Emitter<'a> {
    b: Builder,
    program: &'a Program,
    options: &'a Options,
    glsl: Word,
    ty: Types,
    floats: HashMap<u32, Word>,
    vec4s: HashMap<[u32; 4], Word>,
    defs: HashMap<u16, [u32; 4]>,
    vars: Vars,
    /// The instruction being emitted, for errors.
    at: usize,
    /// The program is emitted once more ([`Self::run_twins`]).
    again: bool,
    /// Each `texld`'s texel, by its instruction, for that. One whose
    /// coordinates came from the light would be the lit run's.
    texels: HashMap<usize, Word>,
}

/// A builder error is a translator defect, reported rather than unwrapped.
fn built<T>(result: Result<T, rspirv::dr::Error>) -> Result<T, TranslateError> {
    result.map_err(|e| TranslateError::Build(e.to_string()))
}

impl<'a> Emitter<'a> {
    pub(super) fn run(
        program: &'a Program,
        options: &'a Options,
    ) -> Result<Translated, TranslateError> {
        let usage = scan(program)?;
        let mut b = Builder::new();
        b.set_version(SPIRV_VERSION.0, SPIRV_VERSION.1);
        b.capability(Capability::Shader);
        // `mesh_bindless.frag`'s set, as glslang writes it for
        // `nonuniformEXT` over runtime arrays.
        b.capability(Capability::ShaderNonUniform);
        b.capability(Capability::RuntimeDescriptorArray);
        b.capability(Capability::SampledImageArrayNonUniformIndexing);
        b.extension(DESCRIPTOR_INDEXING);
        let glsl = b.ext_inst_import(GLSL_STD_450);
        b.memory_model(AddressingModel::Logical, MemoryModel::GLSL450);
        let ty = types(&mut b);
        let mut emitter = Self {
            b,
            program,
            options,
            glsl,
            ty,
            floats: HashMap::new(),
            vec4s: HashMap::new(),
            defs: program.defs.iter().copied().collect(),
            vars: Vars::default(),
            at: 0,
            again: false,
            texels: HashMap::new(),
        };
        emitter.declare(&usage)?;
        emitter.declare_plate();
        emitter.declare_painted(&usage);
        emitter.link_light(&usage)?;
        emitter.link_surface()?;
        emitter.body(&usage)?;
        Ok(Translated {
            words: super::ModuleWords::new(emitter.b.module().assemble()),
            source: (std::sync::Arc::new(program.clone()), *options),
            epilogue: options.epilogue,
            texcoords: mask16(&usage.texcoords),
            colours: mask16(&usage.colours),
            constants: usage
                .constants
                .iter()
                .fold(0, |m, &c| m | 1_u32.checked_shl(u32::from(c)).unwrap_or(0)),
            samplers: usage.samplers.into_iter().collect(),
        })
    }

    fn body(&mut self, usage: &Usage) -> Result<(), TranslateError> {
        let fn_type = self.b.type_function(self.ty.void, []);
        let main =
            built(
                self.b
                    .begin_function(self.ty.void, None, FunctionControl::NONE, fn_type),
            )?;
        built(self.b.begin_block(None))?;
        let zero = self.splat(0.0);
        for &r in &usage.temps {
            let var = self
                .b
                .variable(self.ty.fn_vec4, None, StorageClass::Function, Some(zero));
            self.vars.temps.insert(r, var);
        }
        for &t in &usage.texture_regs {
            let var = self
                .b
                .variable(self.ty.fn_vec4, None, StorageClass::Function, Some(zero));
            self.vars.texture_regs.insert(t, var);
        }
        if usage.writes_colour_out {
            let var = self
                .b
                .variable(self.ty.fn_vec4, None, StorageClass::Function, Some(zero));
            self.vars.colour_out = Some(var);
        }
        // The pass index, once, after the entry block's
        // variables.
        if let Some(input) = self.vars.pass_input {
            self.vars.pass = Some(self.load(self.ty.u32, input)?);
        }
        self.light_inputs()?;
        self.surface_inputs()?;
        let own = self.fire_colours()?;
        if let Some(surface) = self.vars.surface {
            let [lit, ..] = surface.fires;
            self.light_colours(&own, lit)?;
        }
        let result = self.run_program(usage)?;
        if let Some(surface) = self.vars.surface {
            // What takes no light is the same with fires and without.
            let same = self.xyz(result)?;
            for twin in surface.twins {
                self.store(twin, same)?;
            }
            if !own.is_empty() {
                self.run_twins(usage, surface, &own, zero)?;
            }
        }
        let result = self.epilogue(result)?;
        self.store(self.vars.output, result)?;
        self.store_deep(result)?;
        built(self.b.ret())?;
        built(self.b.end_function())?;
        let mut interface: Vec<Word> = self.vars.texcoords.values().copied().collect();
        interface.extend(self.vars.colours.values().copied());
        interface.extend(self.vars.fog);
        interface.extend(self.vars.plate);
        interface.extend(self.vars.sun);
        interface.extend(self.vars.light.iter().flat_map(|light| {
            let ([lit, _], (facing, _)) = (light.lit, light.facing);
            light.inputs.into_iter().chain([lit]).chain(facing)
        }));
        interface.extend(self.vars.painted);
        interface.extend(self.vars.air_glow);
        interface.extend(self.vars.pass_input);
        interface.push(self.vars.output);
        interface.extend(self.vars.glow.into_iter().flatten());
        interface.extend(self.vars.place);
        interface.sort_unstable();
        self.b
            .entry_point(ExecutionModel::Fragment, main, ENTRY, interface);
        self.b
            .execution_mode(main, ExecutionMode::OriginUpperLeft, []);
        Ok(())
    }

    /// Where a light joins at night (`game_fires_join`), the program twice
    /// more, as `mesh_bindless.frag` runs its stages: over the colour inputs
    /// `own` without the fires, and by day. Inside the branch, so without a
    /// derivative: the texels are the first run's ([`Self::texels`]).
    fn run_twins(
        &mut self,
        usage: &Usage,
        surface: SurfaceVars,
        own: &[(u16, Word)],
        zero: Word,
    ) -> Result<(), TranslateError> {
        let join = self.load(self.ty.bool, surface.join)?;
        let (joins, merge) = (self.b.id(), self.b.id());
        built(self.b.selection_merge(merge, SelectionControl::NONE))?;
        built(self.b.branch_conditional(join, joins, merge, []))?;
        built(self.b.begin_block(Some(joins)))?;
        self.again = true;
        let [_, twins @ ..] = surface.fires;
        for (fires, twin) in twins.into_iter().zip(surface.twins) {
            // By number: the map's own order changes from run to run, and with
            // it the module the pipeline cache knows.
            let written: Vec<Word> = (usage.temps.iter())
                .filter_map(|r| self.vars.temps.get(r).copied())
                .chain(self.vars.colour_out)
                .collect();
            for var in written {
                self.store(var, zero)?;
            }
            self.light_colours(own, fires)?;
            let colour = self.run_program(usage)?;
            let colour = self.xyz(colour)?;
            self.store(twin, colour)?;
        }
        self.again = false;
        built(self.b.branch(merge))?;
        built(self.b.begin_block(Some(merge)))?;
        Ok(())
    }

    /// The program's instructions over the colour inputs as they are now, and
    /// its colour.
    fn run_program(&mut self, usage: &Usage) -> Result<Word, TranslateError> {
        // `ps_1_0`..`1_3`: a texture register starts as its coordinate set
        // (`texcoord`/`texkill` read it, `tex` overwrites it).
        for &t in &usage.texture_regs {
            let coord = self.load_texcoord(t)?;
            let var = self.var_of(&self.vars.texture_regs, t)?;
            self.store(var, coord)?;
        }
        let program = self.program;
        let mut first = 0;
        while first < program.instructions.len() {
            let partners = program
                .instructions
                .iter()
                .skip(first.saturating_add(1))
                .take_while(|n| n.co_issue)
                .count();
            let end = first.saturating_add(1).saturating_add(partners);
            let group = program.instructions.get(first..end).unwrap_or_default();
            self.group(first, group)?;
            first = end;
        }
        if self.program.version.sm2() {
            match self.vars.colour_out {
                Some(var) => self.load(self.ty.vec4, var),
                None => Err(TranslateError::NoOutput),
            }
        } else {
            // `ps_1_x` has no `oC0`: the colour is `r0`.
            let r0 = self.var_of(&self.vars.temps, COLOUR_TEMP)?;
            self.load(self.ty.vec4, r0)
        }
    }
}

fn mask16(set: &BTreeSet<u16>) -> u16 {
    set.iter()
        .fold(0, |m, &n| m | 1_u16.checked_shl(u32::from(n)).unwrap_or(0))
}

fn types(b: &mut Builder) -> Types {
    /// 32-bit floats and unsigned indices.
    const BITS: u32 = 32;
    // No FP-encoding operand: plain IEEE-754 `OpTypeFloat 32`.
    let f32 = b.type_float(BITS, None);
    let bool = b.type_bool();
    let vec4 = b.type_vector(f32, VEC4);
    let u32 = b.type_int(BITS, UNSIGNED);
    Types {
        void: b.type_void(),
        f32,
        vec2: b.type_vector(f32, VEC2),
        vec3: b.type_vector(f32, VEC3),
        vec4,
        bool,
        bvec3: b.type_vector(bool, VEC3),
        bvec4: b.type_vector(bool, VEC4),
        fn_vec4: b.type_pointer(None, StorageClass::Function, vec4),
        in_f32: b.type_pointer(None, StorageClass::Input, f32),
        in_vec4: b.type_pointer(None, StorageClass::Input, vec4),
        out_vec4: b.type_pointer(None, StorageClass::Output, vec4),
        uniform_vec4: b.type_pointer(None, StorageClass::Uniform, vec4),
        u32,
        in_u32: b.type_pointer(None, StorageClass::Input, u32),
        uniform_u32: b.type_pointer(None, StorageClass::Uniform, u32),
    }
}
