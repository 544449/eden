//! **The texture-stage program a mesh draw runs**.
//!
//! A game pass is a D3D9 texture-stage chain of up to seven stages. This module
//! is the renderer's own copy of one pass's non-final stages: per stage a
//! colour and an alpha [`TssChannel`] (op + two arguments), a texture slot and
//! a texcoord source. `mesh.frag` / `mesh_bindless.frag` interpret it in one
//! precompiled uber-shader (`shaders/stage_program.glsl`; no
//! per-material GLSL). The pass's final (blend) stage is **not** here: it is
//! [`super::MeshDraw::blend`] and [`super::MeshDraw::alpha_test`].
//!
//! # What a stage computes
//!
//! Colour first, then alpha, each `op(arg1, arg2)` with `CURRENT` = the
//! previous stage's result and, **at stage 0, `CURRENT` = `DIFFUSE`** (D3D9).
//! Lighting reaches a stage **only through `DIFFUSE`**: a chain that never
//! reads it is unlit, whatever its blend row, so never key lighting on the
//! blend op. **`DIFFUSE` is Eden's per-pixel light sum with alpha 1 and
//! `TFACTOR` is [`StageMaterial::tfactor`]**, which the caller fills from the
//! sub-model colour.
//!
//! No per-stage saturate by default. [`StageClamp::D3d9`]
//! (`EDEN_STAGE_CLAMP=1`) clamps each stage to 0-1, as D3D9 does.
//!
//! # Refused, never drawn silently
//!
//! [`TssOp::from_d3d`] accepts ten `D3DTEXTUREOP`s. `DISABLE` (1) is a
//! **trap**: what the game draws then is not known, so it is refused with
//! [`StageRefusal::is_trap`] for the caller to count. `BUMPENVMAP` (22) and
//! every other value are refused too.

use super::AtlasId;

/// Stage slots per program. A pass has 7 stages **including** the final one,
/// so at most 6 here; 7 is the table size and an upper bound.
pub const MAX_TSS_STAGES: usize = 7;

/// A stage op, at `D3DTEXTUREOP` level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TssOp {
    /// `D3DTOP_SELECTARG1` (2): `a1`.
    SelectArg1,
    /// `D3DTOP_SELECTARG2` (3): `a2`.
    SelectArg2,
    /// `D3DTOP_MODULATE` (4): `a1 * a2`.
    Modulate,
    /// `D3DTOP_MODULATE2X` (5): `2 * a1 * a2`.
    Modulate2x,
    /// `D3DTOP_ADD` (7): `a1 + a2`.
    Add,
    /// `D3DTOP_ADDSMOOTH` (11): `a1 + a2 * (1 - a1)`.
    AddSmooth,
    /// `D3DTOP_BLENDTEXTUREALPHA` (13): `mix(a2, a1, texel.a)`.
    BlendTextureAlpha,
    /// `D3DTOP_BLENDTEXTUREALPHAPM` (15): `a1 + a2 * (1 - texel.a)`.
    BlendTextureAlphaPm,
    /// `D3DTOP_BLENDCURRENTALPHA` (16): `mix(a2, a1, current.a)`.
    BlendCurrentAlpha,
    /// `D3DTOP_MODULATEALPHA_ADDCOLOR` (18): `a1 + a1.a * a2`.
    ModulateAlphaAddColour,
}

impl TssOp {
    /// The op for a `D3DTEXTUREOP` value, or the refusal.
    ///
    /// # Errors
    ///
    /// [`StageRefusal::Op`] for `DISABLE` (the trap), `BUMPENVMAP` and any
    /// other value outside [`TssOp`].
    pub const fn from_d3d(d3d: u32) -> Result<Self, StageRefusal> {
        Ok(match d3d {
            2 => Self::SelectArg1,
            3 => Self::SelectArg2,
            4 => Self::Modulate,
            5 => Self::Modulate2x,
            7 => Self::Add,
            11 => Self::AddSmooth,
            13 => Self::BlendTextureAlpha,
            15 => Self::BlendTextureAlphaPm,
            16 => Self::BlendCurrentAlpha,
            18 => Self::ModulateAlphaAddColour,
            _ => return Err(StageRefusal::Op { d3d }),
        })
    }

    /// The `D3DTEXTUREOP` value.
    #[must_use]
    pub const fn d3d(self) -> u32 {
        match self {
            Self::SelectArg1 => 2,
            Self::SelectArg2 => 3,
            Self::Modulate => 4,
            Self::Modulate2x => 5,
            Self::Add => 7,
            Self::AddSmooth => 11,
            Self::BlendTextureAlpha => 13,
            Self::BlendTextureAlphaPm => 15,
            Self::BlendCurrentAlpha => 16,
            Self::ModulateAlphaAddColour => 18,
        }
    }

    /// The code `stage_program.glsl` switches on. Keep in step with its
    /// `TSS_*` constants.
    const fn code(self) -> u32 {
        match self {
            Self::SelectArg1 => 0,
            Self::SelectArg2 => 1,
            Self::Modulate => 2,
            Self::Modulate2x => 3,
            Self::Add => 4,
            Self::AddSmooth => 5,
            Self::BlendTextureAlpha => 6,
            Self::BlendTextureAlphaPm => 7,
            Self::BlendCurrentAlpha => 8,
            Self::ModulateAlphaAddColour => 9,
        }
    }
}

/// An argument source, `D3DTA_*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TssArg {
    /// This stage's texel.
    Texture,
    /// The previous stage's result; `DIFFUSE` at stage 0.
    Current,
    /// The lit vertex colour: Eden's light sum, alpha 1 (see module docs).
    Diffuse,
    /// The texture factor.
    TFactor,
}

/// One argument, optionally complemented (`D3DTA_COMPLEMENT`, `1 - x`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TssArgRef {
    /// The source.
    pub source: TssArg,
    /// `1 - source`.
    pub complement: bool,
}

impl TssArgRef {
    /// The source, not complemented.
    #[must_use]
    pub const fn plain(source: TssArg) -> Self {
        Self {
            source,
            complement: false,
        }
    }

    const fn bits(self) -> u32 {
        let source = match self.source {
            TssArg::Texture => 0,
            TssArg::Current => 1,
            TssArg::Diffuse => 2,
            TssArg::TFactor => 3,
        };
        source | if self.complement { 4 } else { 0 }
    }
}

/// One channel of one stage: `op(arg1, arg2)`. Any argument swap is applied by
/// the caller, so `arg1` is what reaches `D3DTSS_*ARG1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TssChannel {
    /// The op.
    pub op: TssOp,
    /// `D3DTSS_COLORARG1` / `ALPHAARG1`.
    pub arg1: TssArgRef,
    /// `D3DTSS_COLORARG2` / `ALPHAARG2`.
    pub arg2: TssArgRef,
}

impl TssChannel {
    /// `op(arg1, arg2)`, neither complemented.
    #[must_use]
    pub const fn new(op: TssOp, arg1: TssArg, arg2: TssArg) -> Self {
        Self {
            op,
            arg1: TssArgRef::plain(arg1),
            arg2: TssArgRef::plain(arg2),
        }
    }

    /// `SELECTARG2` over `CURRENT`, writing no alpha argument (the device
    /// default `ALPHAARG2 = CURRENT` is assumed).
    pub const PASS_THROUGH: Self = Self::new(TssOp::SelectArg2, TssArg::Texture, TssArg::Current);

    /// Whether its op uses `source`.
    #[must_use]
    pub fn reads(self, source: TssArg) -> bool {
        let used_arg1 = !matches!(self.op, TssOp::SelectArg2);
        let used_arg2 = !matches!(self.op, TssOp::SelectArg1);
        (used_arg1 && self.arg1.source == source) || (used_arg2 && self.arg2.source == source)
    }
}

/// Words per stage-table record: three `uvec4` (`StageProgram::words`).
pub(crate) const RECORD_WORDS: usize = 12;

/// One bit per stage slot, [`MAX_TSS_STAGES`] of them: the header's slot-present
/// and plate-stage masks.
const STAGE_BITS: u8 = 0x7F;
/// Header bit of the slot-present mask (`stage_program.glsl`
/// `PROGRAM_PRESENT_SHIFT`).
const HEADER_PRESENT_SHIFT: u32 = 8;
/// Header bit of the plate-stage mask (`stage_program.glsl` `PROGRAM_PLATE_SHIFT`).
const HEADER_PLATE_SHIFT: u32 = 16;
/// Header bit set when every stage's result is clamped to 0-1
/// (`stage_program.glsl` `PROGRAM_SATURATE_SHIFT`, [`StageClamp::D3d9`]).
const HEADER_SATURATE_SHIFT: u32 = 24;

/// Stage-word bit of the UV transform index (`stage_program.glsl`
/// `STAGE_UV_XFORM_SHIFT`): 3 bits, `1 +` the stage's affine in the record's
/// block, `0` = none ([`uv_transform_block`]).
const STAGE_UV_XFORM_SHIFT: u32 = 26;

/// The record word holding the stage-table row of its UV-transform block
/// (`stage_program.glsl` reads it as `p2.y`).
pub(crate) const UV_BLOCK_WORD: usize = 9;

/// A 2-component texture transform, the six floats the game's texture
/// matrix keeps:
/// `u' = m[0] u + m[1] v + m[2]`, `v' = m[3] u + m[4] v + m[5]`.
pub type UvAffine = [f32; 6];

/// The environment variable that selects [`StageClamp::D3d9`] when `1`.
pub const STAGE_CLAMP_ENV: &str = "EDEN_STAGE_CLAMP";

/// Whether each stage's result is clamped to 0-1 before the next stage reads
/// it (a toggle, default no clamp).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StageClamp {
    /// No clamp: a lit MODULATE2X reaches 2.
    #[default]
    Gles,
    /// The D3D9 fixed-function device: every stage saturates
    /// (`clamp(2*tex*Color0, 0, 1)`).
    D3d9,
}

impl StageClamp {
    /// [`StageClamp::D3d9`] when [`STAGE_CLAMP_ENV`] is `1`, else the default.
    #[must_use]
    pub fn from_env() -> Self {
        if crate::switches::var(STAGE_CLAMP_ENV).as_deref() == Some("1") {
            Self::D3d9
        } else {
            Self::Gles
        }
    }

    /// The header bits this setting adds to [`StageProgram::words`].
    const fn header_bits(self) -> u32 {
        match self {
            Self::Gles => 0,
            Self::D3d9 => 1 << HEADER_SATURATE_SHIFT,
        }
    }
}

/// Where a stage's texcoord comes from (`texArray`).
///
/// The three generated coordinates: `-1` = view-space POSITION `.xy`, `-2` =
/// view-space NORMAL `.xy`, `-3` = the view-space EYE vector reflected about
/// the view-space normal, `R = 2(N.E)N - E`, through the sphere-map remap
/// `u = 0.5 R.x + 0.5`, `v = -0.5 R.y + 0.5`. Computed per vertex.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StageTexCoord {
    /// Mesh UV set `n`.
    Uv(u8),
    /// Generated camera-space position (`-1`).
    CameraPosition,
    /// Generated camera-space normal (`-2`).
    CameraNormal,
    /// Generated camera-space reflection vector (`-3`).
    CameraReflection,
    /// The same vector with NO sphere-map bias, `(R.x, R.y)`: a `-3` stage
    /// whose texTransform is `-1`. A transformed stage's bias lives in its
    /// matrix; with no matrix the stage reads `v.xy`.
    CameraReflectionRaw,
    /// `-1` through the sphere-map remap
    /// (`u = 0.5 x + 0.5`, `v = -0.5 y + 0.5`): a layered generated layer
    /// without TRANSFORM. Code 4 plus stage word bit 31.
    CameraPositionRemapped,
    /// `-2`, likewise: code 5 plus bit 31.
    CameraNormalRemapped,
}

impl StageTexCoord {
    /// The 3-bit code `stage_program.glsl`'s `stage_uv` switches on: UV set
    /// `0..=3`, then 4/5/6 for `-1`/`-2`/`-3`, 7 for the raw `-3`; `None`
    /// for a UV set the vertex stage does not emit.
    #[must_use]
    pub const fn code(self) -> Option<u8> {
        match self {
            Self::Uv(n) if n <= 3 => Some(n),
            Self::Uv(_) => None,
            Self::CameraPosition | Self::CameraPositionRemapped => Some(4),
            Self::CameraNormal | Self::CameraNormalRemapped => Some(5),
            Self::CameraReflection => Some(6),
            Self::CameraReflectionRaw => Some(7),
        }
    }

    /// Whether stage word bit 31 asks `stage_program.glsl` for the
    /// sphere-map remap ([`StageTexCoord::CameraPositionRemapped`],
    /// [`StageTexCoord::CameraNormalRemapped`]).
    #[must_use]
    pub const fn remapped(self) -> bool {
        matches!(
            self,
            Self::CameraPositionRemapped | Self::CameraNormalRemapped
        )
    }
}

/// One non-final stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StageDesc {
    /// `COLOROP` and its arguments.
    pub colour: TssChannel,
    /// `ALPHAOP` and its arguments.
    pub alpha: TssChannel,
    /// Which of the draw's [`StageMaterial::textures`] this stage samples,
    /// `None` for a textureless stage.
    pub texture: Option<u8>,
    /// The texcoord it samples with.
    pub tex_coord: StageTexCoord,
}

/// Why a stage program was refused. Nothing partial is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum StageRefusal {
    /// No stages.
    #[error("a stage program needs at least one stage")]
    Empty,
    /// More than [`MAX_TSS_STAGES`].
    #[error("{count} stages, at most {MAX_TSS_STAGES}")]
    TooManyStages {
        /// The count.
        count: usize,
    },
    /// A `D3DTEXTUREOP` outside [`TssOp`]; `1` is the trap.
    #[error("D3DTEXTUREOP {d3d} is not implemented (1 = DISABLE, the client's trap)")]
    Op {
        /// The value.
        d3d: u32,
    },
    /// A texture slot past [`MAX_TSS_STAGES`].
    #[error("stage {stage} names texture slot {slot}")]
    Slot {
        /// The stage.
        stage: usize,
        /// The slot.
        slot: u8,
    },
    /// A stage reads `TEXTURE` but has no texture.
    #[error("stage {stage} reads TEXTURE but samples none")]
    TextureArgWithoutTexture {
        /// The stage.
        stage: usize,
    },
    /// A texcoord source the vertex stage does not emit: a UV set past 3.
    #[error("stage {stage} needs texcoord {tex_coord:?}, which the mesh pass does not emit")]
    TexCoord {
        /// The stage.
        stage: usize,
        /// The source.
        tex_coord: StageTexCoord,
    },
}

impl StageRefusal {
    /// Whether this is the trap: a stage op that lowers to `D3DTOP_DISABLE`.
    /// What the game draws then is not known; the caller counts it.
    #[must_use]
    pub const fn is_trap(&self) -> bool {
        matches!(self, Self::Op { d3d: 1 })
    }
}

/// A validated stage program: 1 to [`MAX_TSS_STAGES`] stages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StageProgram {
    stages: [StageDesc; MAX_TSS_STAGES],
    count: u8,
    /// Bit `i`: stage `i` is a PLATE stage ([`StageProgram::with_plate_stages`]).
    plate: u8,
    /// Bit `i`: stage `i`'s sampler clamps U / V
    /// ([`StageProgram::with_clamped_axes`]).
    clamp: StageAxes,
    /// Per-stage LOD bias masks ([`StageProgram::with_stage_tex_flags`]).
    bias: StageAxes,
}

/// Per-stage clamp masks: bit `i` = stage `i` clamps that axis.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct StageAxes {
    /// Stages whose sampler clamps U.
    pub u: u8,
    /// Stages whose sampler clamps V.
    pub v: u8,
}

impl StageAxes {
    /// No stage clamps.
    pub const WRAP: Self = Self { u: 0, v: 0 };
}

/// Stage-word bit of the stage's address code (`stage_program.glsl`
/// `STAGE_ADDRESS_SHIFT`): 2 bits, [`address_code`].
const STAGE_ADDRESS_SHIFT: u32 = 29;

/// Stage word bit 31: [`StageTexCoord::remapped`].
const STAGE_REMAP_SHIFT: u32 = 31;

/// Record word 10 holds the stages' LOD bias
/// (`stage_program.glsl` `stage_lod_bias`): bit `i` = stage `i` at `-0.5`,
/// bit [`STAGE_BIAS_PLUS_SHIFT`]` + i` = `+0.5`.
const BIAS_WORD: usize = 10;

/// The `+0.5` half of [`BIAS_WORD`] (`stage_program.glsl`
/// `STAGE_BIAS_PLUS_SHIFT`).
const STAGE_BIAS_PLUS_SHIFT: u32 = 8;

/// A sampler's address code: bit 0 clamps U, bit 1 clamps V (`0` wraps
/// both). Indexes [`ADDRESS_CODES`] samplers.
#[must_use]
pub(super) const fn address_code(clamp_u: bool, clamp_v: bool) -> u8 {
    (if clamp_u { 1 } else { 0 }) | if clamp_v { 2 } else { 0 }
}

/// How many address codes there are: one sampler each.
pub(super) const ADDRESS_CODES: usize = 4;

/// Stage 0 of [`StageProgram::LEGACY`].
const LEGACY_STAGE: StageDesc = StageDesc {
    colour: TssChannel::new(TssOp::Modulate, TssArg::Texture, TssArg::Diffuse),
    alpha: TssChannel::new(TssOp::SelectArg1, TssArg::Texture, TssArg::Current),
    texture: Some(0),
    tex_coord: StageTexCoord::Uv(0),
};

impl StageProgram {
    /// **What every draw ran before stage programs existed**: slot 0's texel
    /// times the light, alpha from the texel — `albedo * lit` in the old
    /// `mesh.frag`, reproduced byte for byte
    /// (`the_legacy_program_reproduces_the_pre_stage_shader_byte_for_byte`).
    /// A draw with no [`StageMaterial`] runs this on [`super::MeshDraw::atlas`].
    pub const LEGACY: Self = Self {
        stages: [LEGACY_STAGE; MAX_TSS_STAGES],
        count: 1,
        plate: 0,
        clamp: StageAxes::WRAP,
        bias: StageAxes::WRAP,
    };

    /// Validates `stages` into a program.
    ///
    /// # Errors
    ///
    /// [`StageRefusal`]: empty, too long, a slot past the table, a `TEXTURE`
    /// read on a textureless stage, or a texcoord the pass cannot emit.
    pub fn new(stages: &[StageDesc]) -> Result<Self, StageRefusal> {
        let first = *stages.first().ok_or(StageRefusal::Empty)?;
        if stages.len() > MAX_TSS_STAGES {
            return Err(StageRefusal::TooManyStages {
                count: stages.len(),
            });
        }
        let mut out = [first; MAX_TSS_STAGES];
        for (i, (slot, stage)) in out.iter_mut().zip(stages).enumerate() {
            match stage.texture {
                Some(t) if usize::from(t) >= MAX_TSS_STAGES => {
                    return Err(StageRefusal::Slot { stage: i, slot: t });
                }
                None if stage.colour.reads(TssArg::Texture)
                    || stage.alpha.reads(TssArg::Texture) =>
                {
                    return Err(StageRefusal::TextureArgWithoutTexture { stage: i });
                }
                _ => {}
            }
            if stage.texture.is_some() && stage.tex_coord.code().is_none() {
                return Err(StageRefusal::TexCoord {
                    stage: i,
                    tex_coord: stage.tex_coord,
                });
            }
            *slot = *stage;
        }
        Ok(Self {
            stages: out,
            count: u8::try_from(stages.len()).unwrap_or(u8::MAX),
            plate: 0,
            clamp: StageAxes::WRAP,
            bias: StageAxes::WRAP,
        })
    }

    /// The same program with `stages` for its own: stage `i` keeps the plate,
    /// clamp and bias marks stage `i` had.
    ///
    /// # Errors
    ///
    /// As [`StageProgram::new`].
    pub fn with_stages(self, stages: &[StageDesc]) -> Result<Self, StageRefusal> {
        let new = Self::new(stages)?;
        Ok(Self {
            stages: new.stages,
            count: new.count,
            ..self
        })
    }

    /// Whether some stage's colour reads the light: `DIFFUSE`, or `CURRENT`
    /// at stage 0, which is the same.
    #[must_use]
    pub fn reads_light(&self) -> bool {
        let stages = self.stages.iter().take(usize::from(self.count));
        stages.enumerate().any(|(i, stage)| {
            stage.colour.reads(TssArg::Diffuse) || (i == 0 && stage.colour.reads(TssArg::Current))
        })
    }

    /// The same program with the stages in `axes` sampling through a
    /// clamping sampler on that axis (`D3DTADDRESS_CLAMP`): a textured stage
    /// whose layer's texFlags carry `0x80` (U) / `0x100` (V). Bits on
    /// textureless stages and past the program's stages are dropped.
    #[must_use]
    pub fn with_clamped_axes(mut self, axes: StageAxes) -> Self {
        let textured = self
            .stages()
            .iter()
            .zip(0u8..)
            .filter(|(s, _)| s.texture.is_some())
            .fold(0u8, |m, (_, i)| m | 1 << i);
        self.clamp = StageAxes {
            u: axes.u & textured,
            v: axes.v & textured,
        };
        self
    }

    /// The same program with each textured stage's
    /// MIPMAPLODBIAS from its layer's texFlags `tex_flags[i]`
    /// (`crate::anisotropy::stage_sampling`, the world sampler rule:
    /// `-0.5` for `0x8000`, else `+0.5` for `0x4000`). The shader
    /// adds it per stage, so the stages share their samplers. Stages past
    /// `tex_flags` take none.
    #[must_use]
    pub fn with_stage_tex_flags(mut self, tex_flags: &[u32]) -> Self {
        let mut bias = StageAxes::WRAP;
        for ((stage, &flags), i) in self.stages().iter().zip(tex_flags).zip(0u8..) {
            if stage.texture.is_none() {
                continue;
            }
            let lod_bias = crate::anisotropy::stage_sampling(flags, false, None).lod_bias;
            if lod_bias < 0.0 {
                bias.u |= 1 << i;
            } else if lod_bias > 0.0 {
                bias.v |= 1 << i;
            }
        }
        self.bias = bias;
        self
    }

    /// The per-stage clamp masks ([`StageProgram::with_clamped_axes`]).
    #[must_use]
    pub const fn clamped_axes(&self) -> StageAxes {
        self.clamp
    }

    /// Per texture slot, the `address_code` of the first stage sampling
    /// it: what a path that binds one sampler per slot (the classic set)
    /// takes.
    #[must_use]
    pub fn slot_address_codes(&self) -> [u8; MAX_TSS_STAGES] {
        let mut out = [0u8; MAX_TSS_STAGES];
        let mut seen = 0u8;
        for (stage, i) in self.stages().iter().zip(0u32..) {
            let Some(slot) = stage.texture else {
                continue;
            };
            let bit = 1u8.checked_shl(u32::from(slot)).unwrap_or(0);
            if seen & bit != 0 {
                continue;
            }
            seen |= bit;
            if let Some(code) = out.get_mut(usize::from(slot)) {
                *code = self.stage_address_code(i);
            }
        }
        out
    }

    /// Stage `i`'s [`address_code`].
    fn stage_address_code(&self, i: u32) -> u8 {
        let on = |mask: u8| 1u8.checked_shl(i).is_some_and(|bit| mask & bit != 0);
        address_code(on(self.clamp.u), on(self.clamp.v))
    }

    /// The same program with the stages in `mask` (bit `i` = stage `i`)
    /// marked as sampling the prop's **baked lightmap** (blit slot 3). Such a
    /// stage's texel is weighted by the shadow mode's plate weight
    /// (`shadow_sample.glsl` `game_stage_plate_weight`), `mix(1, texel, w)`: the
    /// bake whole in BAKED, white in OFF and DYNAMIC. The stage's op still runs, so
    /// a `MODULATE2X(plate, DIFFUSE)` keeps its x2 and a `SELECTARG1(plate)` pass
    /// multiplies by white. Bits past the program's stages are ignored.
    #[must_use]
    pub const fn with_plate_stages(mut self, mask: u8) -> Self {
        self.plate = mask & STAGE_BITS;
        self
    }

    /// Bit `i` set: stage `i` is a plate stage.
    #[must_use]
    pub const fn plate_stages(&self) -> u8 {
        self.plate
    }

    /// The stages, in order.
    #[must_use]
    pub fn stages(&self) -> &[StageDesc] {
        self.stages
            .get(..usize::from(self.count))
            .unwrap_or_default()
    }

    /// The [`RECORD_WORDS`] words the shaders read (`stage_program.glsl`):
    /// word 0 = count (bits 0-3) | slot-present mask (bits 8-14) | plate
    /// stages (bits 16-22, [`StageProgram::with_plate_stages`]) | saturate
    /// (bit 24, [`StageClamp::D3d9`]); words
    /// 1..=7 = one per stage: colour op 0-3, alpha op 4-7, colour arg1 8-10,
    /// arg2 11-13, alpha arg1 14-16, arg2 17-19 (source 2 bits + complement),
    /// slot 20-22 (7 = none), texcoord 23-25 ([`StageTexCoord::code`]),
    /// UV transform 26-28 (zero here, [`uv_transform_block`]), address
    /// code 29-30 ([`address_code`], [`StageProgram::with_clamped_axes`]);
    /// word 8 = TFACTOR as RGBA8 (`r` low byte); word 9 = the UV-transform
    /// block's first stage-table row (zero here, set by the uploader);
    /// word 10 = the stages' LOD bias ([`BIAS_WORD`]); 11 zero. `present` bit
    /// `k` = slot `k` has a texture to sample.
    #[must_use]
    pub(crate) fn words(
        &self,
        present: u8,
        tfactor: [u8; 4],
        clamp: StageClamp,
    ) -> [u32; RECORD_WORDS] {
        let mut words = [0u32; RECORD_WORDS];
        if let Some(header) = words.first_mut() {
            *header = u32::from(self.count)
                | (u32::from(present & STAGE_BITS) << HEADER_PRESENT_SHIFT)
                | (u32::from(self.plate & STAGE_BITS) << HEADER_PLATE_SHIFT)
                | clamp.header_bits();
        }
        for ((word, stage), i) in words.iter_mut().skip(1).zip(self.stages()).zip(0u32..) {
            *word = u32::from(self.stage_address_code(i)) << STAGE_ADDRESS_SHIFT
                | stage.colour.op.code()
                | stage.alpha.op.code() << 4
                | stage.colour.arg1.bits() << 8
                | stage.colour.arg2.bits() << 11
                | stage.alpha.arg1.bits() << 14
                | stage.alpha.arg2.bits() << 17
                | u32::from(stage.texture.unwrap_or(7)) << 20
                | u32::from(stage.tex_coord.code().unwrap_or(0)) << 23
                | u32::from(stage.tex_coord.remapped()) << STAGE_REMAP_SHIFT;
        }
        if let Some(word) = words.get_mut(8) {
            *word = u32::from_le_bytes(tfactor);
        }
        if let Some(word) = words.get_mut(BIAS_WORD) {
            *word = u32::from(self.bias.u) | u32::from(self.bias.v) << STAGE_BIAS_PLUS_SHIFT;
        }
        words
    }
}

/// A draw's stage program and the textures its slots name.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StageMaterial {
    /// The program.
    pub program: StageProgram,
    /// Slot `k`'s texture; `None` samples the draw's opaque base colour, as
    /// the legacy untextured path does.
    pub textures: [Option<AtlasId>; MAX_TSS_STAGES],
    /// `D3DRS_TEXTUREFACTOR`, RGBA8: the sub-model colour
    /// (halved when `materialFlags & 0x2000`). [`StageMaterial::WHITE`] is the
    /// default.
    pub tfactor: [u8; 4],
    /// Stage `i`'s texture transform this frame (the game's per-model texture
    /// matrix the stage's layer names),
    /// applied to a mesh-UV texcoord; `None` passes the UV through. The
    /// caller rewrites it per frame ([`super::super::Scene::set_stages`]).
    pub uv_transforms: [Option<UvAffine>; MAX_TSS_STAGES],
}

impl StageMaterial {
    /// Opaque white TFACTOR.
    pub const WHITE: [u8; 4] = [255; 4];

    /// No stage transforms its texcoord.
    pub const NO_UV_TRANSFORMS: [Option<UvAffine>; MAX_TSS_STAGES] = [None; MAX_TSS_STAGES];
}

/// ORs each transformed stage's affine index into `words` (stage word bits
/// 26-28) and returns the block of rows those indices address, in order:
/// empty when no stage transforms. Only a textured stage on a mesh UV set
/// takes one; a generated texcoord's 3-component matrix is not modelled.
/// The caller appends the block after the record and stores its first row
/// in word [`UV_BLOCK_WORD`].
pub(crate) fn uv_transform_block(
    words: &mut [u32; RECORD_WORDS],
    material: &StageMaterial,
) -> Vec<[u32; 4]> {
    let mut block = Vec::new();
    let mut index: u32 = 0;
    let stages = material.program.stages();
    for (i, (stage, affine)) in stages.iter().zip(material.uv_transforms).enumerate() {
        let Some(m) = affine.filter(|_| {
            stage.texture.is_some() && matches!(stage.tex_coord, StageTexCoord::Uv(n) if n <= 3)
        }) else {
            continue;
        };
        index = index.saturating_add(1);
        if let Some(word) = words.get_mut(i.saturating_add(1)) {
            *word |= index << STAGE_UV_XFORM_SHIFT;
        }
        block.push([m[0].to_bits(), m[1].to_bits(), m[2].to_bits(), 0]);
        block.push([m[3].to_bits(), m[4].to_bits(), m[5].to_bits(), 0]);
    }
    block
}

#[cfg(test)]
mod picture_tests;
#[cfg(test)]
mod tests;
