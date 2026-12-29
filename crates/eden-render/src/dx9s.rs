//! The DX9S translator: a material's Direct3D 9 pixel program becomes a
//! SPIR-V fragment module that computes the same colour (`rspirv` writes the
//! SPIR-V).
//!
//! # What crosses into this crate
//!
//! [`Program`] is this crate's own description of a decoded program — plain
//! data, no lifetime, no asset type. `eden-assets`' decoder
//! (`material::dx9s::ps`) produces the same shape from the archive's bytes; a
//! consumer converts one into the other field for field. **No material type
//! is in the seam set**, so the renderer never names the
//! parser's type.
//!
//! # Semantics, and the two references
//!
//! Every instruction computes what Direct3D 9 defines for it: that is the
//! reference. The GLSL forms of the programs disagree in a few rules;
//! [`Dialect::ClientGlsl`] reproduces those for A/B, [`Dialect::D3d9`] is the
//! default. Where neither reference defines a form the translator **refuses** it
//! ([`TranslateError`]) — a wrong program draws a plausible wrong picture, a
//! refusal draws the fixed-function pass and says why.
//!
//! # The binding contract ([`Translated`]; the record form, [`record`])
//!
//! * texture coordinate set `t#` → input `Location` [`TEXCOORD_LOCATION`]` + #`;
//!   vertex colour `v#` → [`COLOUR_LOCATION`]` + #`, both `vec4`; the draw's
//!   pass index → the flat `uint` at [`PASS_LOCATION`];
//! * `c#` → `vec4` element `#` of the draw's pass record (the pass table,
//!   set [`record::RECORD_SET`] binding [`record::PASSES_BINDING`]),
//!   [`MAX_CONSTANTS`] long; a `def` constant is baked into the module and
//!   the record's element is not read;
//! * sampler `s#` → the image and sampler the pass record names in the
//!   registries' arrays; `ps_2_0`'s by its `dcl` (2D / cube; a volume sampler
//!   is refused), `ps_1_x`'s 2D;
//! * the result → output `Location 0`, `vec4`, after the [`Epilogue`]: the
//!   alpha test and the fog D3D9 runs on it (the fog factor at input
//!   [`FOG_LOCATION`], the haze colour in the render-state block at
//!   [`record::RENDER_STATE_BINDING`]). The classic
//!   form (a per-pass constants block and combined samplers) is gone.
//!
//! [`Translated::entry_point`] turns the words into a device module; its
//! `// SAFETY:` argument is why runtime-made SPIR-V may reach the driver.
//!
//! Source: instruction semantics from the Direct3D 9 shader reference.

use std::sync::Arc;

use vulkano::shader::{EntryPoint, ShaderModule, ShaderModuleCreateInfo};

use crate::{
    device::RenderDevice,
    error::RenderError,
    mesh::{AlphaTest, FogTarget},
};

pub mod caster;
pub mod cube;
pub mod draw;
mod emit;
mod kept;
mod pass_state;
pub mod record;
pub mod vertex;
pub mod vs;

pub use pass_state::{AddressMode, Filter, PassState, SamplerState};

#[cfg(test)]
mod gpu_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod vertex_gpu_tests;

/// The first texture coordinate set's input location (`t0`).
pub const TEXCOORD_LOCATION: u32 = 0;
/// The first vertex colour's input location (`v0`), after the eight sets.
pub const COLOUR_LOCATION: u32 = 8;
/// The fog factor's input location (`dx9s.vert`'s `v_fog`, 1 = clear), after
/// the two colours.
pub const FOG_LOCATION: u32 = 10;
/// The plate weight's input location (`dx9s.vert`'s `v_plate`,
/// `game_stage_plate_weight`), read by [`Options::plates`] samplers.
pub const PLATE_LOCATION: u32 = 11;
/// `dx9s.vert`'s `v_sun`: `rgb` what the clamp cut off the lit output, `w` the
/// air fog's transmittance.
pub const SUN_LOCATION: u32 = 12;
/// The record form's pass index input (`dx9s_record.vert`'s
/// `v_pass`, flat): the draw's row in the pass table ([`record`]).
pub const PASS_LOCATION: u32 = 13;
/// `dx9s.vert`'s `v_lit`, flat: how the pass is lit (`dx9s_pass_bits.glsl`
/// `GAME_LIT_*`).
pub const LIT_LOCATION: u32 = 14;
/// `dx9s.vert`'s `v_light`: `w` how much of the sun `v0` holds; for a pass with
/// [`Options::painted`] `rgb` the light its colour is scaled by.
pub const LIGHT_LOCATION: u32 = 15;
/// The first of `dx9s.vert`'s weather outputs
/// (`v_surface_world`, `v_surface_normal`, each a `vec4` at the next
/// location), read where the sun's shadow is ([`Options::ao`]).
pub const SURFACE_LOCATION: u32 = 16;
/// How many inputs [`SURFACE_LOCATION`] starts (two; the
/// rig and the haze the linked library reads from set 0 itself).
pub const SURFACE_INPUTS: u32 = 2;
/// `dx9s.vert`'s set 1, which holds the maps the fragment stage reads too.
pub const AIR_VOLUME_SET: u32 = 1;
/// The froxel fog's volume in the same set ([`Options::air`]).
pub const AIR_VOLUME_BINDING: u32 = 18;

/// `ps_2_0`'s register files, the widest pixel model retail carries:
/// temporaries `r0..r11`.
pub const MAX_TEMPS: u16 = 12;
/// Constants `c0..c31`.
pub const MAX_CONSTANTS: u16 = 32;
/// Texture coordinate sets `t0..t7`.
pub const MAX_TEXCOORDS: u16 = 8;
/// Samplers `s0..s15`.
pub const MAX_SAMPLERS: u16 = 16;
/// Vertex colours `v0`, `v1`.
pub const MAX_COLOURS: u16 = 2;

/// A pixel program's version, `ps_<major>_<minor>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Version {
    /// `1` or `2`.
    pub major: u8,
    /// `1`..`4` for `ps_1_x`, `0` for `ps_2_0`.
    pub minor: u8,
}

impl Version {
    /// `ps_2_0` and later: declared samplers, `oC0`, read-only `t#`.
    #[must_use]
    pub const fn sm2(self) -> bool {
        self.major >= 2
    }

    /// `ps_1_4` and later: texture instructions take a source.
    #[must_use]
    pub const fn ps_1_4_or_later(self) -> bool {
        /// `ps_1_4`'s minor version.
        const PS_1_4_MINOR: u8 = 4;
        self.sm2() || self.minor >= PS_1_4_MINOR
    }
}

/// A register file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum File {
    /// `r#`.
    Temp,
    /// `v#`: the two vertex colours.
    Input,
    /// `c#`.
    Const,
    /// `t#`: the texture register (`ps_1_x`) or texture coordinate (`ps_2_0`).
    Texture,
    /// `oC#`.
    ColorOut,
    /// `s#` (`ps_2_0`).
    Sampler,
}

/// A register.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Reg {
    /// Its file.
    pub file: File,
    /// Its number.
    pub index: u16,
}

/// A source modifier (`D3DSHADER_PARAM_SRCMOD_TYPE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Modifier {
    /// None.
    None,
    /// `-x`.
    Negate,
    /// `x - 0.5`.
    Bias,
    /// `-(x - 0.5)`.
    BiasNegate,
    /// `_bx2`: `(x - 0.5) * 2`.
    Sign,
    /// `-(x - 0.5) * 2`.
    SignNegate,
    /// `1 - x`.
    Complement,
    /// `2x`.
    X2,
    /// `-2x`.
    X2Negate,
    /// `_dz` on a `ps_1_4` `texld` source: `.xy / .z`.
    DivideZ,
    /// `_dw` on a `ps_1_4` `texld` source: `.xy / .w`.
    DivideW,
    /// `|x|`.
    Abs,
    /// `-|x|`.
    AbsNegate,
}

/// A source operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Source {
    /// The register read.
    pub reg: Reg,
    /// Component `i` reads component `swizzle[i]` (`0` = x).
    pub swizzle: [u8; 4],
    /// Its modifier.
    pub modifier: Modifier,
}

/// A destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Dest {
    /// The register written.
    pub reg: Reg,
    /// Write mask, bit 0 = x.
    pub mask: u8,
    /// `_sat`.
    pub saturate: bool,
    /// `_x2/_x4/_x8` (`1..=3`) or `_d2/_d4/_d8` (`-1..=-3`), `0` for none.
    pub shift: i8,
}

/// What an instruction computes (Direct3D 9 names): `eden-d3d9`'s, the
/// type `eden-assets`' decoder produces too.
pub use eden_d3d9::PsOp as Op;

/// A `ps_2_0` `texld`'s form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TexForm {
    /// `texld`.
    Plain,
    /// `texldp`.
    Project,
    /// `texldb`.
    Bias,
}

/// One instruction.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Instruction {
    /// What it computes.
    pub op: Op,
    /// Where it writes.
    pub dst: Dest,
    /// Its sources, in token order.
    pub src: Vec<Source>,
    /// Co-issued with the previous instruction (`ps_1_x` `+`).
    pub co_issue: bool,
    /// [`Op::TexLd`]'s form.
    pub tex: TexForm,
}

/// A `ps_2_0` sampler declaration's texture type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SamplerKind {
    /// `dcl_2d`.
    Dim2,
    /// `dcl_cube`.
    Cube,
    /// `dcl_volume`.
    Volume,
}

/// A decoded pixel program.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Program {
    /// Its version.
    pub version: Version,
    /// The instructions in order (a `ps_1_4` `phase` carries no meaning here:
    /// registers keep their values across it).
    pub instructions: Vec<Instruction>,
    /// `def c#, x, y, z, w` as raw IEEE bits.
    pub defs: Vec<(u16, [u32; 4])>,
    /// `ps_2_0` sampler declarations; below `ps_2_0`, the caller's: the
    /// bound texture's type (a sampler not named is 2D).
    pub samplers: Vec<(u16, SamplerKind)>,
}

/// Which rules decide where the two disagree.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Dialect {
    /// Direct3D 9. The reference.
    #[default]
    D3d9,
    /// The GLSL forms: `_sat` dropped beside a shift,
    /// `_dz`/`_dw` ignored, `cmp` selecting on `a < 0`, `rsq` without `|x|`,
    /// `lrp` as `mix`, `nrm` as `normalize`, `min`/`max` as the GLSL
    /// functions, co-issued instructions one after the other.
    ClientGlsl,
}

/// What the D3D9 device does to the program's colour after the program,
/// baked into the module: Vulkan has no
/// fixed-function alpha test or fog, so both become fragment code.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Epilogue {
    /// `ALPHATESTENABLE` / `ALPHAFUNC` / `ALPHAREF` on the output alpha;
    /// `None` = off.
    pub alpha_test: Option<AlphaTest>,
    /// `FOGENABLE`: the colour's `rgb` mixed toward the target by the fog
    /// factor; `None` = off, and the module reads no fog factor.
    pub fog: Option<FogTarget>,
}

/// How to translate.
#[derive(Debug, Clone, Copy, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, not a mode"
)]
pub struct Options {
    /// Whose rules decide the disagreements.
    pub dialect: Dialect,
    /// `ps_1_0`..`1_3`: texture stages whose `tex` divides its coordinate by
    /// `.w` (`D3DTTFF_PROJECTED`).
    pub projected: u16,
    /// The alpha test and fog after the program; the default (both off)
    /// leaves the program's colour untouched.
    pub epilogue: Epilogue,
    /// Samplers (bit `s#`) bound to the prop's baked lightmap (its plate
    /// layer): their texel is `mix(1, texel, w)` with the vertex stage's plate
    /// weight, as `mesh.frag`'s plate stages (OURS: the bake fades
    /// out where the dynamic sun shadow covers, so the two never darken twice).
    pub plates: u16,
    /// Constants (bit `c#`) holding the
    /// sun's colour (`grLightDirDiffuse0`): each read is scaled by the sun's
    /// shadow at the pixel, so a pixel program that
    /// lights with the sun itself (a bump program's `mad r0, r0, c0, v1`)
    /// takes the shadow as a vertex-lit one does. Only with the generated
    /// vertex stage (`dx9s.vert` writes the inputs; an authored one does not).
    pub sun: u32,
    /// OURS: the lit colour inputs take the sun's shadow and the screen AO at
    /// the pixel: the module links `dx9s_light.frag`'s compiled functions and
    /// calls `game_dx9s_light` over them. Only with the generated vertex stage
    /// (`dx9s.vert` writes the inputs; an authored one does not).
    pub ao: bool,
    /// OURS: the weather's surfaces
    /// (`surface.glsl`: the wet film's sheen, puddles and ripples, the snow,
    /// frost and dust) on the colour before the fog, and the light of fires
    /// (`point_light.glsl`) on the colour inputs. The module links
    /// `dx9s_surface.frag`'s compiled functions and calls `game_dx9s_surface`
    /// over the inputs at [`SURFACE_LOCATION`] and the sun's shadow, the
    /// weather's block and maps in set 1 (`draw::SURFACE_BINDING`) and the
    /// rig and camera in set 0. A caller translates
    /// without it and the scene takes [`Translated::with_surface`] while the
    /// weather's surfaces or the lights are on. Only with the generated
    /// vertex stage (`dx9s.vert` writes the inputs; an authored one does
    /// not).
    pub surface: bool,
    /// OURS: a fogging epilogue also takes the air's fog
    /// at the vertex (`emit` `air_fog`: the transmittance in the input at
    /// [`SUN_LOCATION`]'s `w`, the glow in [`SURFACE_LOCATION`] + 1's). Only
    /// with the generated vertex stage (`dx9s.vert` writes both, `(1, 0)` on
    /// a draw before the apply; an authored one does not).
    pub air: bool,
    /// OURS: the pass's light is painted into its textures (a leaf card times
    /// a light texture), so no light of the map reaches it: its colour is
    /// scaled, before the weather and the fog, by the light the vertex stage
    /// writes at [`LIGHT_LOCATION`] (`LightRig::painted_light`, 1 with none
    /// set). A program that reads a vertex colour ignores it: it is lit. Only with the generated
    /// vertex stage.
    pub painted: bool,
    /// OURS: the module leaves a second output beside its colour, how deep what
    /// it draws is, for a glow that lights the world (`glow_deep.glsl`). The
    /// glow asks for it ([`Translated::with_glow`]).
    pub glow: bool,
    // No `.a = .r` flag on DXTN samplers: a `DXTN` texture samples as a
    // D3D9 `DXT5` does, `(0x80, G, B, X)`, so a program reads X from `.w`
    // itself.
}

/// A module's SPIR-V words: shared, and hashed once, when they are made. Every
/// part asks for its pipeline by them several times a load (map 287493: 1644
/// parts, and its foliage), and a module with the linked surface code is many
/// times a plain one: copied and hashed at each question, they held its first
/// frame for over a second.
#[derive(Debug, Clone)]
pub(crate) struct ModuleWords {
    words: Arc<[u32]>,
    hash: u64,
}

impl ModuleWords {
    fn new(words: Vec<u32>) -> Self {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        words.hash(&mut hasher);
        Self {
            hash: hasher.finish(),
            words: words.into(),
        }
    }

    /// Whether anything but this one holds the words.
    fn shared(&self) -> bool {
        Arc::strong_count(&self.words) > 1
    }
}

impl std::ops::Deref for ModuleWords {
    type Target = [u32];

    fn deref(&self) -> &[u32] {
        &self.words
    }
}

impl AsRef<[u32]> for ModuleWords {
    fn as_ref(&self) -> &[u32] {
        &self.words
    }
}

impl PartialEq for ModuleWords {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.words, &other.words)
            || (self.hash == other.hash && self.words == other.words)
    }
}

impl Eq for ModuleWords {}

impl std::hash::Hash for ModuleWords {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        state.write_u64(self.hash);
    }
}

/// A translated program and what it binds.
///
/// Only [`translate`] makes one (the module is private), which is what
/// [`Translated::entry_point`]'s safety argument rests on.
#[derive(Debug, Clone, PartialEq)]
pub struct Translated {
    /// The SPIR-V module (version 1.0, `Shader`, fragment entry `main`).
    words: ModuleWords,
    /// The program and options it came from, so
    /// [`Translated::with_surface`] can translate it again.
    source: (Arc<Program>, Options),
    /// What runs after the program ([`Options::epilogue`]).
    epilogue: Epilogue,
    /// The texture coordinate sets it reads (bit `#` = `t#`).
    pub texcoords: u16,
    /// The vertex colours it reads (bit `#` = `v#`).
    pub colours: u16,
    /// The block constants it reads (bit `#` = `c#`; `def`s excluded).
    pub constants: u32,
    /// The samplers it binds, by number, with their texture type.
    pub samplers: Vec<(u16, SamplerKind)>,
}

/// Why a program is refused, and where (`at` = instruction index).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TranslateError {
    /// A register number past its file's size.
    #[error("instruction {at}: {file:?} register {index} is out of range")]
    RegisterOutOfRange {
        /// The instruction.
        at: usize,
        /// The file.
        file: File,
        /// The number.
        index: u16,
    },
    /// A destination in a file the version cannot write.
    #[error("instruction {at}: a {file:?} register cannot be written")]
    ReadOnlyDestination {
        /// The instruction.
        at: usize,
        /// The file.
        file: File,
    },
    /// A source in a file arithmetic cannot read (`oC#`, `s#`).
    #[error("instruction {at}: a {file:?} register cannot be read here")]
    UnreadableSource {
        /// The instruction.
        at: usize,
        /// The file.
        file: File,
    },
    /// A `ps_2_0` sampler used without a `dcl`.
    #[error("instruction {at}: sampler {index} has no declaration")]
    UndeclaredSampler {
        /// The instruction.
        at: usize,
        /// The sampler.
        index: u16,
    },
    /// An instruction with the wrong number or kind of operands.
    #[error("instruction {at}: {op:?} has the wrong operands")]
    Operands {
        /// The instruction.
        at: usize,
        /// Its op.
        op: Op,
    },
    /// A form neither reference defines, or one this dialect cannot express.
    #[error("instruction {at}: {what}")]
    Unsupported {
        /// The instruction.
        at: usize,
        /// What.
        what: &'static str,
    },
    /// A `ps_2_0` program that never writes `oC0`.
    #[error("the program never writes its colour output")]
    NoOutput,
    /// The SPIR-V builder refused an instruction (a translator defect).
    #[error("the SPIR-V builder refused: {0}")]
    Build(String),
}

/// Translates `program` into a SPIR-V fragment module.
///
/// # Errors
///
/// A [`TranslateError`] for anything neither reference defines (a volume
/// sampler too: the registries have no `texture3D[]`); nothing partial is
/// returned.
pub fn translate(program: &Program, options: &Options) -> Result<Translated, TranslateError> {
    kept::translated(program, options)
}

impl Translated {
    /// Whether the module carries the weather's surfaces
    /// ([`Options::surface`]).
    #[must_use]
    pub const fn takes_surface(&self) -> bool {
        self.source.1.surface
    }

    /// The same program and options with the
    /// weather's surfaces linked in ([`Options::surface`]); itself when it
    /// has them. The scene asks for it when the weather's surfaces or the
    /// lights turn on (`Scene::set_dx9s`), so a map with neither never pays for
    /// the linked code (its translation, or its pipelines' compile).
    ///
    /// # Errors
    ///
    /// As [`translate`].
    pub fn with_surface(&self) -> Result<Self, TranslateError> {
        if self.takes_surface() {
            return Ok(self.clone());
        }
        let (program, options) = &self.source;
        kept::translated(
            program,
            &Options {
                surface: true,
                ..*options
            },
        )
    }

    /// The same program and options with the second output of a glow that
    /// lights the world ([`Options::glow`]).
    ///
    /// # Errors
    ///
    /// As [`translate`].
    pub(crate) fn with_glow(&self) -> Result<Self, TranslateError> {
        let (program, options) = &self.source;
        kept::translated(
            program,
            &Options {
                glow: true,
                ..*options
            },
        )
    }

    /// The same program and options cut by `test`.
    ///
    /// # Errors
    ///
    /// As [`translate`].
    pub(crate) fn with_alpha_test(&self, test: AlphaTest) -> Result<Self, TranslateError> {
        let (program, options) = &self.source;
        kept::translated(
            program,
            &Options {
                epilogue: Epilogue {
                    alpha_test: Some(test),
                    ..options.epilogue
                },
                ..*options
            },
        )
    }

    /// The SPIR-V module's words.
    #[must_use]
    pub fn words(&self) -> &[u32] {
        &self.words
    }

    /// [`Self::words`] as a map's key.
    pub(crate) const fn module(&self) -> &ModuleWords {
        &self.words
    }

    /// The alpha test and fog baked into the module: the
    /// [`Options::epilogue`] it was translated with.
    #[must_use]
    pub const fn epilogue(&self) -> Epilogue {
        self.epilogue
    }

    /// Whether the program lights with the sun itself ([`Options::sun`]) and
    /// so takes the sun's shadow.
    #[must_use]
    pub const fn reads_sun(&self) -> bool {
        self.source.1.sun != 0
    }

    /// Whether the module scales its colour by the painted light
    /// ([`Options::painted`]).
    #[must_use]
    pub const fn paints_light(&self) -> bool {
        self.source.1.painted && self.colours == 0
    }

    /// The module on `device`, and its fragment entry point.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if vulkano refuses the module (its own parse
    /// and capability checks) or it has no `main`.
    pub fn entry_point(&self, device: &RenderDevice) -> Result<EntryPoint, RenderError> {
        // SAFETY: `ShaderModule::new` requires SPIR-V valid for the device;
        // these words are runtime-made, so validity rests on how they can be
        // made, not on a build-time artefact:
        // 1. Only `translate` constructs a `Translated` (`words` is private,
        //    there is no other constructor), so the words are the emitter's.
        // 2. The emitter writes a closed set of forms (`emit.rs`): a fixed
        //    preamble (SPIR-V 1.0, `Shader` only, `GLSL.std.450`, Logical /
        //    GLSL450, fixed types); declarations from pass 1's range-checked
        //    usage (inputs at locations 0..8 and 8..10, the flat pass index,
        //    the pass table, one runtime array per sampler kind and the
        //    `sampler[]` array at fixed record-set bindings, and from the
        //    epilogue a `float` input at 10 and the render-state `Block`); one
        //    function whose `Function` variables all
        //    open the entry block; then one form per instruction and the
        //    epilogue's. Every form takes `vec4` ids and yields a `vec4` id
        //    (or, `texkill` and the alpha test, none), so typing is local to
        //    the form and holds for any sequence of them; the only control
        //    flow is `texkill`'s and the alpha test's one-level selection
        //    (header, kill block, merge), which stays structured in any
        //    sequence.
        // 3. Every form — each op, source modifier, destination shift x
        //    saturate x mask, sampler kind, texture form and epilogue, in both
        //    dialects — passes `spirv-val --target-env vulkan1.0`
        //    (`dx9s::tests`, made exhaustive over the enums by a match), and
        //    so does every retail program (the population test).
        // 4. Vulkan 1.0 / SPIR-V 1.0 with `Shader` and the descriptor-indexing
        //    capabilities the bindless baseline requires; vulkano still parses
        //    the module and checks its capabilities, and any refusal is
        //    returned, not unwrapped.
        let module = unsafe {
            ShaderModule::new(
                Arc::clone(device.device()),
                ShaderModuleCreateInfo::new(&self.words),
            )
        }
        .map_err(RenderError::vulkan("create the translated shader module"))?;
        module
            .entry_point(emit::ENTRY)
            .ok_or_else(|| RenderError::Vulkan {
                context: "find the translated shader's entry point",
                source: format!("the module has no `{}` entry point", emit::ENTRY).into(),
            })
    }
}
