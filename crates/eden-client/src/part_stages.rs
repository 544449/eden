//! **A part's texture-stage program as plain data.**
//!
//! `eden_assets::material::stages::build_program` builds a material's passes
//! from its layers; this module takes **every pass** (pass 0, then
//! [`PartStages::later`]), drops each pass's final (blend)
//! stage — pass 0's is `MeshDraw::blend` / `alpha_test` already, a later
//! pass's is [`LaterPass::op`] — and lowers each
//! remaining stage to `D3DTEXTUREOP` level through `GR_TEXOP_TO_D3D`:
//! the row's arg swap applied per channel (colour
//! pair keyed on the colour op, alpha pair on the alpha op), its arg1
//! complement OR-ed in, and alpha op `0x10` as `SELECTARG2(CURRENT)` with no
//! argument read. Stage textures (an index into the
//! material's own layer run, both dialects) become `.dat`
//! file ids through the model's `0x0FA5` table, deduplicated into at most
//! seven slots.
//!
//! Plain data because `eden-client` names no `eden-render` type; `eden-cli`
//! maps it to `eden_render::StageMaterial` and counts what the renderer
//! refuses.
//!
//! # The mod2x latch
//!
//! While a map's latch is set, every layered `(texFlags & 0x22) == 0x22` layer
//! draws as MODULATE2X, so a layered material builds twice here and the caller
//! picks by the map's level (`MapTerrain::doubles_models`)
//! ([`MaterialStages::get`]). The rewrite's `0x2000` (TFACTOR halved, `(c >> 1)
//! & 0x7f7f7f7f`) is [`PartStages::tfactor_halved`], applied by the caller.
//!
//! The stage lowering is `eden_assets::material::stages`'s.

use std::collections::BTreeSet;
use std::sync::Arc;

use eden_assets::animation::color_anim::ColorAnim;
use eden_assets::animation::constant_anim::{ConstantTracks, read_constant_tracks};
use eden_assets::animation::tex_anim::{TEX_ANIM_V_FLIP, TexAnim, UvAffine};
use eden_assets::map::FileId;
use eden_assets::material::amet::MAX_MATERIAL_LAYERS;
use eden_assets::material::stages::{
    MAX_STAGE_BUDGET, OP_PASSTHROUGH, StageArg, StageArgRef, StageError, StageLayer, StagePass,
    StageTexCoord, StageTransform, build_program, layered_layers, promote_mod2x, texop_row,
};
use eden_assets::material::types::SortBand;
use eden_assets::material::{LayeredMaterials, MaterialSection, TexFlags};
use eden_assets::model::{MaterialIndex, MeshDesc, SequencePlayback, Skeleton, TextureTable};

/// The most slots a program names: `eden_render::MAX_TSS_STAGES`.
pub const MAX_SLOTS: usize = 7;

/// An argument source, `D3DTA_*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartArg {
    /// This stage's texel.
    Texture,
    /// The previous stage's result (`DIFFUSE` at stage 0).
    Current,
    /// The lit vertex colour.
    Diffuse,
    /// The texture factor.
    TFactor,
}

/// One argument and its complement bit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartArgRef {
    /// The source.
    pub source: PartArg,
    /// `1 - source`.
    pub complement: bool,
}

/// One channel: `D3DTEXTUREOP` and the two arguments as they reach
/// `*ARG1` / `*ARG2` (swap already applied).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartChannel {
    /// The `D3DTEXTUREOP` (1 = `DISABLE`, the trap).
    pub d3d_op: u32,
    /// `ARG1`.
    pub arg1: PartArgRef,
    /// `ARG2`.
    pub arg2: PartArgRef,
}

/// `SELECTARG2` over `CURRENT`, no argument written.
const PASS_THROUGH: PartChannel = PartChannel {
    d3d_op: 3,
    arg1: PartArgRef {
        source: PartArg::Current,
        complement: false,
    },
    arg2: PartArgRef {
        source: PartArg::Current,
        complement: false,
    },
};

/// Where a stage's texcoord comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartTexCoord {
    /// Mesh UV set `n`.
    Uv(u8),
    /// Generated `-1` camera-space position, `-2` normal, `-3` reflection.
    Generated(i8),
}

/// texFlags bit 7: the stage's sampler clamps U.
pub const TEXFLAG_CLAMP_U: u32 = 0x80;
/// texFlags bit 8: the stage's sampler clamps V.
pub const TEXFLAG_CLAMP_V: u32 = 0x100;
/// The texFlags bits that set the stage's filters (`0x2000` anisotropy 4,
/// `0x4000` / `0x8000` LOD bias, `0x10000` / `0x20000` mips; `eden_render`'s
/// `anisotropy::stage_sampling` applies them).
pub const TEXFLAG_SAMPLER_BITS: u32 = 0x3_E000;

/// A textured stage's sampler address modes: `D3DSAMP_ADDRESSU` / `ADDRESSV` =
/// 3 (`D3DTADDRESS_CLAMP`) for [`TEXFLAG_CLAMP_U`] / [`TEXFLAG_CLAMP_V`] when
/// the stage has a texture; otherwise the default, WRAP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StageAddress {
    /// U clamps.
    pub clamp_u: bool,
    /// V clamps.
    pub clamp_v: bool,
    /// The texFlags' [`TEXFLAG_SAMPLER_BITS`].
    pub sampler_flags: u32,
    /// Its texture has one level and no mip chain ([`one_level_textures`]).
    pub one_level: bool,
}

impl StageAddress {
    /// Both axes wrap.
    pub const WRAP: Self = Self {
        clamp_u: false,
        clamp_v: false,
        sampler_flags: 0,
        one_level: false,
    };

    /// A textured stage's modes from its texFlags.
    #[must_use]
    pub const fn of_tex_flags(flags: u32) -> Self {
        Self {
            clamp_u: flags & TEXFLAG_CLAMP_U != 0,
            clamp_v: flags & TEXFLAG_CLAMP_V != 0,
            sampler_flags: flags & TEXFLAG_SAMPLER_BITS,
            one_level: false,
        }
    }
}

/// One non-final stage of pass 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartStage {
    /// `COLOROP`.
    pub colour: PartChannel,
    /// `ALPHAOP`.
    pub alpha: PartChannel,
    /// Which of [`PartStages::textures`] it samples, or `None`.
    pub slot: Option<u8>,
    /// Its texcoord (`Uv(0)` on a textureless stage, unread).
    pub tex_coord: PartTexCoord,
    /// It samples a layer naming **blit slot 3**: a map prop's baked
    /// lightmap (`eden_assets::map::prop_lightmaps`), or the model's own
    /// texture there when the map supplies none. Its slot holds no other
    /// layer's texture, so an instance can swap it alone
    /// ([`PartStages::plate_slots`]).
    pub plate: bool,
    /// The composite blit slot (`0..=5`, the layer's combine byte,
    /// `eden_assets::composite::blit_slot_for`) its layer names: where a
    /// texture in the model's blit array replaces the table's — a player's
    /// composite atlas at 0..=2, the plate at 3. Its slot holds no other
    /// layer's texture.
    pub blit: Option<u8>,
    /// The model texture-matrix slot this stage's texcoord goes through
    /// (which texture-animation channel `i` writes as slot `i`;
    /// [`PartStages::uv_anims`]), or `None` for no matrix (`-1`). Layered:
    /// slot 0 (the zero-filled transform array) on a `TexFlags::TRANSFORM`
    /// layer, else none (`eden_assets::material::stages::layered_layers`).
    /// Binary: the `GRSN` transform word through the material's UV-animation
    /// table ([`material_stages`]).
    pub transform: Option<u8>,
    /// The stage's texTransform is not `-1`
    /// (`eden_assets::material::stages::StageTransform::None`), whether or
    /// not Eden resolved its slot. `false` on a generated texcoord means the
    /// raw vector is used: no sphere-map bias.
    pub matrix: bool,
    /// Its sampler's address modes ([`StageAddress::WRAP`] untextured).
    pub address: StageAddress,
}

/// Pass 0 of a part's material, ready to map, and its later passes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartStages {
    /// The non-final stages, `1..=6`.
    pub stages: Vec<PartStage>,
    /// Slot `k`'s texture `.dat` file id; `None` is the white texture (a layer
    /// whose table entry is empty or past the table).
    pub textures: Vec<Option<u32>>,
    /// The material builds more than one pass.
    pub multi_pass: bool,
    /// The mod2x rewrite fired: the material carries `0x2000` and TFACTOR is
    /// halved (`(c >> 1) & 0x7f7f7f7f`).
    pub tfactor_halved: bool,
    /// The model's texture-animation channels, slot order
    /// (`eden_assets::animation::tex_anim`); `None` when it has none.
    pub uv_anims: Option<UvAnims>,
    /// The material's colour ramp: TEXTUREFACTOR per frame ([`TfactorTrack`]);
    /// `None` keeps the static colour.
    pub tfactor_track: Option<TfactorTrack>,
    /// Passes `1..`, in order: each one draws
    /// the same geometry again after pass 0 with its own stages, blend row
    /// and alpha test. Empty for a single-pass material and on a later
    /// pass's own [`LaterPass::program`].
    pub later: Vec<Result<LaterPass, LaterRefusal>>,
}

/// One pass `k >= 1` of a multi-pass material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaterPass {
    /// The pass index, `1..8`.
    pub index: u8,
    /// Its non-final stages, slots and the model's UV channels
    /// ([`PartStages::later`] empty).
    pub program: PartStages,
    /// The final stage's op: the pass's `BLEND_TABLE` row
    /// (`StagePass::blend_op`).
    pub op: u32,
    /// The alpha test's `0xC0` selector. Every non-final stage whose alpha op
    /// is not the pass-through writes `(texFlags >> 18) & 1` to the selector
    /// the final stage reads, so the LAST such stage decides; none leaves it 0.
    pub sharp_cutout: bool,
    /// `ZFUNC EQUAL` (at `p >= 1`); `false` = `LESSEQUAL`,
    /// material flag `0x40`. Assumed clear for model materials: the shader-pass
    /// flag `0x10`, which also keeps `LESSEQUAL`. Depth test and write are pass
    /// 0's (the pass-flag terms likewise).
    pub depth_equal: bool,
    /// Shader flag `0x40000000`: the game biases this pass's depth by
    /// `-p / 65535`. Eden draws it unbiased; the census counts it.
    pub depth_bias: bool,
}

impl LaterPass {
    /// The pass's framebuffer equation and alpha test, resolved as pass 0's
    /// are (`blend_state_of`).
    #[must_use]
    pub fn draw_state(&self) -> crate::scene::geometry::BlendState {
        crate::scene::geometry::blend_state_of(crate::geometry::BlendInputs {
            op: Some(self.op),
            sharp_cutout: self.sharp_cutout,
            ..crate::geometry::BlendInputs::OPAQUE
        })
    }
}

/// Why a later pass is not drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaterRefusal {
    /// The material is a binary one with a `DX9S` technique: that program,
    /// one pass, is what draws, never the `GRSN` passes. Pass 0 stays drawn
    /// until the translator runs the program.
    Dx9s,
    /// A non-final colour op in `0x161716` (`StagePass::is_trapped`): it
    /// does not translate and the pass draws nothing.
    Trapped,
    /// The pass has no stage, so no final op names its blend row.
    NoFinalOp,
    /// Eden could not lower it.
    Lower(PartStagesRefusal),
}

impl LaterRefusal {
    /// A short stable name for the refusal histogram.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Dx9s => "DX9S program",
            Self::Trapped => "trapped (DISABLE)",
            Self::NoFinalOp => "no final op",
            Self::Lower(refusal) => refusal.name(),
        }
    }
}

/// A model's texture-animation channels, shared by its parts, and the
/// sequence clock a placed instance starts with.
///
/// Equal when they are the same allocation or hold equal channels; `Eq`
/// holds because a value is always the same allocation as itself.
#[derive(Debug, Clone)]
pub struct UvAnims {
    /// The channels, slot order.
    pub anims: Arc<[TexAnim]>,
    /// The model's colour ramps, which a material names by id
    /// ([`TfactorTrack`]).
    pub ramps: Arc<[ColorAnim]>,
    /// The model's shader-constant tracks, which a material constant names by
    /// id (`eden_assets::animation::constant_anim`).
    pub constants: Arc<ConstantTracks>,
    /// The instance sequence a placed prop starts on: sequence 0 at its
    /// start, flags 0 (`SequencePlayback::default_for_prop`). `None` when the
    /// model has no playable sequence 0; its sequence-time channels then read
    /// their first key.
    pub seed: Option<SequencePlayback>,
}

impl PartialEq for UvAnims {
    fn eq(&self, other: &Self) -> bool {
        self.seed == other.seed
            && (Arc::ptr_eq(&self.anims, &other.anims) || self.anims == other.anims)
            && (Arc::ptr_eq(&self.ramps, &other.ramps) || self.ramps == other.ramps)
            && (Arc::ptr_eq(&self.constants, &other.constants) || self.constants == other.constants)
    }
}

impl Eq for UvAnims {}

impl UvAnims {
    /// The model's channels and colour ramps from its `0x0FA1` skeleton;
    /// `None` without a skeleton, without either, or when the section will
    /// not walk.
    #[must_use]
    pub fn of_skeleton(skeleton: Option<&[u8]>) -> Option<Self> {
        let bytes = skeleton?;
        let anims = eden_assets::animation::tex_anim::read_tex_anims(bytes)?;
        let ramps = eden_assets::animation::color_anim::read_color_anims(bytes)?;
        let constants = read_constant_tracks(bytes).unwrap_or_default();
        let seed = Skeleton::parse(bytes)
            .ok()
            .and_then(|parsed| SequencePlayback::default_for_prop(&parsed));
        let tracks = !constants.floats.is_empty()
            || !constants.bytes.is_empty()
            || !constants.coord4fs.is_empty();
        (!anims.is_empty() || !ramps.is_empty() || tracks).then(|| Self {
            anims: Arc::from(anims),
            ramps: Arc::from(ramps),
            constants: Arc::new(constants),
            seed,
        })
    }

    /// The channels with the v-flip applied for the geometry's layered layers.
    /// Every layered layer of the geometry counts, not only the drawn ones: a
    /// layer naming a channel id gets that channel's index as its
    /// `texTransform` (`resolve_layered_slots`); then a layer whose texcoord is
    /// generated (`texArray < 0`) and whose texFlags carry `0x800`
    /// (`TRANSFORM`) on disk ORs [`TEX_ANIM_V_FLIP`] into the flags of the
    /// channel at its `texTransform`, so that channel's matrix ends in the
    /// `[−1, 1] → [0, 1]` remap (`TexAnim::affine`). The flag lands on the
    /// shared channel record: every layer and binary material reading that
    /// channel sees it.
    ///
    /// Such layers name a channel id, and no pregame model has one.
    #[must_use]
    pub fn with_generated_flips(self, layered: &LayeredMaterials) -> Self {
        self.with_flips(layered.layers.iter().map(|layer| {
            (
                layer.tex_coord.is_generated() && layer.tex_flags.contains(TexFlags::TRANSFORM),
                layer.tex_transform,
            )
        }))
    }

    /// [`UvAnims::with_generated_flips`] over `(flips, channel id)` per layer:
    /// the channel [`layered_slot`] resolves for each flipping layer gets
    /// [`TEX_ANIM_V_FLIP`]; a slot past the channels (none at all) flags
    /// nothing.
    pub(crate) fn with_flips(self, layers: impl IntoIterator<Item = (bool, u32)>) -> Self {
        let flipped: std::collections::BTreeSet<usize> = layers
            .into_iter()
            .filter(|&(flips, _)| flips)
            .filter_map(|(_, id)| usize::try_from(layered_slot(id, Some(&self))).ok())
            .filter(|&slot| slot < self.anims.len())
            .collect();
        if flipped.iter().all(|&slot| {
            self.anims
                .get(slot)
                .is_some_and(|a| a.flags & TEX_ANIM_V_FLIP != 0)
        }) {
            return self;
        }
        let anims: Vec<TexAnim> = self
            .anims
            .iter()
            .enumerate()
            .map(|(slot, anim)| {
                let mut anim = anim.clone();
                if flipped.contains(&slot) {
                    anim.flags |= TEX_ANIM_V_FLIP;
                }
                anim
            })
            .collect();
        Self {
            anims: Arc::from(anims),
            ..self
        }
    }
}

/// `MaterialFlags::word1` bit 2: the ramp runs on the placed instance's
/// sequence time, not free on the global model clock.
const RAMP_SEQUENCE_CLOCK: u32 = 0x4;

/// The opacity a ramp's alpha is scaled by: full for a new instance; nothing
/// Eden places changes it.
const PLACED_OPACITY: f32 = 1.0;

/// A material's colour ramp: the TEXTUREFACTOR a model's submodels take every
/// frame. A material whose ramp word is non-zero takes the skeleton's first
/// ramp with that id (`eden_assets::animation::color_anim` has the ramp).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TfactorTrack {
    /// The ramp.
    pub ramp: Arc<ColorAnim>,
    /// `RAMP_SEQUENCE_CLOCK`: the instance's sequence time.
    pub sequence_clock: bool,
}

impl TfactorTrack {
    /// The material's ramp, when `word` (the material's ramp word) names one of
    /// `uv_anims`' and `eligible` (a layered material's pixel-shader byte is 0;
    /// any binary one) holds.
    fn of(uv_anims: Option<&UvAnims>, word: u32, word1: u32, eligible: bool) -> Option<Self> {
        if word == 0 || !eligible {
            return None;
        }
        let ramp = uv_anims?.ramps.iter().find(|ramp| ramp.id == word)?;
        Some(Self {
            ramp: Arc::new(ramp.clone()),
            sequence_clock: word1 & RAMP_SEQUENCE_CLOCK != 0,
        })
    }

    /// This frame's TEXTUREFACTOR, RGBA: the ramp at the instance's sequence
    /// time `sequence_tick`, or free-running at the global model clock
    /// `global_ticks`; each byte halved under `halved` (the mod2x rewrite,
    /// `(c >> 1) & 0x7f7f7f7f`). `None` on a ramp of fewer than two keys.
    #[must_use]
    pub fn tfactor(&self, global_ticks: u64, sequence_tick: i32, halved: bool) -> Option<[u8; 4]> {
        let time = if self.sequence_clock {
            sequence_tick
        } else {
            self.ramp.phase(global_ticks)
        };
        let [blue, green, red, alpha] = self.ramp.sample(time, PLACED_OPACITY)?;
        let rgba = [red, green, blue, alpha];
        Some(if halved { rgba.map(|c| c >> 1) } else { rgba })
    }
}

/// The sequence time a part whose model has no playable sequence 0 reads:
/// before every key, so a sequence-time channel holds its first key.
pub const NO_SEQUENCE_TICK: i32 = i32::MIN;

impl PartStages {
    /// Marks every stage, in any pass, sampling one of `files`
    /// ([`StageAddress::one_level`]).
    fn mark_one_level(&mut self, files: &BTreeSet<u32>) {
        for stage in &mut self.stages {
            let file = stage
                .slot
                .and_then(|k| self.textures.get(usize::from(k)).copied())
                .flatten();
            stage.address.one_level = file.is_some_and(|id| files.contains(&id));
        }
        for pass in self.later.iter_mut().flatten() {
            pass.program.mark_one_level(files);
        }
    }

    /// Per texture slot, the address modes of the first stage sampling it
    /// (a Vulkan slot binds one sampler).
    #[must_use]
    pub fn slot_addresses(&self) -> [StageAddress; MAX_SLOTS] {
        let mut out = [StageAddress::WRAP; MAX_SLOTS];
        let mut seen = [false; MAX_SLOTS];
        for stage in &self.stages {
            let Some(k) = stage.slot.map(usize::from) else {
                continue;
            };
            if let (Some(at), Some(done)) = (out.get_mut(k), seen.get_mut(k))
                && !*done
            {
                *at = stage.address;
                *done = true;
            }
        }
        out
    }

    /// Each stage's channel: the [`PartStage::transform`] slot when a
    /// channel writes it. A slot past the channels holds a matrix no channel
    /// animates (a model effect's static slots, not modelled).
    pub fn stage_channels(&self) -> impl Iterator<Item = Option<&TexAnim>> + '_ {
        self.stages.iter().map(|stage| {
            let anims = self.uv_anims.as_ref()?;
            anims.anims.get(usize::from(stage.transform?))
        })
    }

    /// Whether some textured mesh-UV stage reads an animated matrix: the
    /// part's UVs move ([`PartStages::uv_transforms`]).
    #[must_use]
    pub fn has_uv_animation(&self) -> bool {
        self.uv_transforms(0, NO_SEQUENCE_TICK)
            .iter()
            .any(Option::is_some)
    }

    /// Each stage's texture matrix this frame: a global-clock channel
    /// (bit 27) at the global model clock `global_ticks` ([`model_clock_ticks`])
    /// modulo its period, a sequence-time channel at the placed instance's
    /// sequence time `sequence_tick` (`crate::uv_clock`). `None` for a stage
    /// with no channel, no texture, or a generated texcoord (whose 3-component
    /// matrix is not modelled).
    #[must_use]
    pub fn uv_transforms(&self, global_ticks: u64, sequence_tick: i32) -> Vec<Option<UvAffine>> {
        self.stage_channels()
            .zip(&self.stages)
            .map(|(channel, stage)| {
                let uv = stage.slot.is_some() && matches!(stage.tex_coord, PartTexCoord::Uv(_));
                channel
                    .filter(|_| uv)
                    .map(|anim| anim.affine(anim.time(global_ticks, sequence_tick)))
            })
            .collect()
    }

    /// The sequence clock a placed instance of this part's model starts with
    /// ([`UvAnims::seed`]), when a sequence-time channel needs one.
    #[must_use]
    pub fn sequence_seed(&self) -> Option<SequencePlayback> {
        self.uv_anims.as_ref().and_then(|anims| anims.seed)
    }

    /// How many of [`PartStages::uv_transforms`]' channels run on the
    /// global clock, and how many on the instance's sequence time.
    #[must_use]
    pub fn uv_clock_census(&self) -> (usize, usize) {
        self.stage_channels()
            .zip(&self.stages)
            .filter(|(_, stage)| {
                stage.slot.is_some() && matches!(stage.tex_coord, PartTexCoord::Uv(_))
            })
            .filter_map(|(channel, _)| channel)
            .fold((0, 0), |(global, sequence), anim| {
                if anim.is_global_clock() {
                    (global.saturating_add(1), sequence)
                } else {
                    (global, sequence.saturating_add(1))
                }
            })
    }
}

/// The model clock after `seconds` (ticks of 10 us;
/// `eden_particles::clock::seconds_to_ticks`).
#[must_use]
pub fn model_clock_ticks(seconds: f32) -> u64 {
    u64::try_from(eden_particles::clock::seconds_to_ticks(seconds)).unwrap_or(0)
}

impl PartStages {
    /// Bit `i` set: stage `i` is a [`PartStage::plate`] stage.
    #[must_use]
    pub fn plate_mask(&self) -> u8 {
        self.stages
            .iter()
            .enumerate()
            .filter(|(_, stage)| stage.plate)
            .fold(0_u8, |mask, (i, _)| {
                mask | u32::try_from(i)
                    .ok()
                    .and_then(|i| 1_u8.checked_shl(i))
                    .unwrap_or(0)
            })
    }

    /// The slots the plate stages sample: where an instance's own lightmap
    /// replaces the model's.
    pub fn plate_slots(&self) -> impl Iterator<Item = u8> + '_ {
        self.stages
            .iter()
            .filter(|stage| stage.plate)
            .filter_map(|stage| stage.slot)
    }

    /// The slots its stages sample through a layer naming blit `blit`
    /// ([`PartStage::blit`]): where the model's blit array replaces the
    /// table's texture, so an instance swaps them alone — a prop's `271` colour
    /// (blit 2, else 1).
    pub fn blit_slots(&self, blit: u8) -> impl Iterator<Item = u8> + '_ {
        self.stages
            .iter()
            .filter(move |stage| stage.blit == Some(blit))
            .filter_map(|stage| stage.slot)
    }
}

/// Why a part has no stage program. The caller draws today's layer 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartStagesRefusal {
    /// No material section, or the index is past both dialects.
    NoMaterial,
    /// A binary material whose `.amat` has no readable `GRSN` (the `DX9S`
    /// programs, or a fetch/parse failure).
    NoGrsn,
    /// The builder refused.
    Build(StageError),
    /// A stage op past the translate table (`texop_row`).
    OpOutOfTable,
    /// A mesh UV set past 3 (the vertex stage emits 0..=3).
    UvSet,
    /// A stage samples a UV set the geoset's vertex does not carry.
    UvSetMissing,
    /// More distinct textures than slots.
    TooManyTextures,
}

impl PartStagesRefusal {
    /// A short stable name for the refusal histogram.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::NoMaterial => "no material",
            Self::NoGrsn => "binary without GRSN",
            Self::Build(_) => "builder refused",
            Self::OpOutOfTable => "op past the translate table",
            Self::UvSet => "UV set > 3",
            Self::UvSetMissing => "UV set not in the vertex",
            Self::TooManyTextures => "more than 7 textures",
        }
    }
}

/// A part's program with and without the mod2x rewrite. `Arc`-shared by
/// every instance of the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagesPair {
    plain: Result<PartStages, PartStagesRefusal>,
    /// `None` when the rewrite changes nothing (binary, or no `0x22` layer).
    mod2x: Option<Result<PartStages, PartStagesRefusal>>,
}

impl StagesPair {
    /// The variants that built.
    fn programs(&self) -> impl Iterator<Item = &PartStages> {
        [Some(&self.plain), self.mod2x.as_ref()]
            .into_iter()
            .flatten()
            .filter_map(|result| result.as_ref().ok())
    }
}

/// What a geoset carries: its material's program pair, or `None` before
/// anything was built (a synthetic part); and a binary material's picked
/// `DX9S` technique, which draws instead of the `GRSN` passes
/// (`crate::dx9s_material`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MaterialStages(
    Option<Arc<StagesPair>>,
    Option<Arc<crate::dx9s_material::Dx9sTechnique>>,
    /// The per-draw wrapped-lambert verdict ([`wrap_lambert`]).
    bool,
    Option<Arc<LayeredRecipe>>,
    /// The technique under the mod2x latch when it differs
    /// (`crate::layered_ps`'s variant pairs); `None` = `.1` either way.
    Option<Arc<crate::dx9s_material::Dx9sTechnique>>,
);

/// A layered material's builder inputs, kept so a model effect can rebuild
/// it with layers appended (the effect's layers follow the base ones, which are
/// untouched).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayeredRecipe {
    layers: Vec<StageLayer>,
    ids: Vec<Option<u32>>,
    blits: Vec<Option<u8>>,
    /// The material flags (record word 0).
    word0: u32,
    /// The mesh's UV sets 0..=3.
    sets: [bool; 4],
    /// Built without the effect: sort band `0xB`, or its first layer's op `3`.
    exempt: bool,
}

/// One layer a model effect appends (`eden_assets::material::amet`), with
/// its texture as the draw's key (`None`: no texture).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppendedLayer {
    /// The runtime texture op.
    pub op: u32,
    /// The runtime texFlags word.
    pub tex_flags: u32,
    /// Its texcoord.
    pub tex_coord: StageTexCoord,
    /// The texture key the draw resolves.
    pub texture: Option<u32>,
}

/// The resolved sort band the effect skips.
const EFFECT_EXEMPT_SORT: u8 = 0xB;
/// The first-layer op the effect skips.
const EFFECT_EXEMPT_OP: u32 = 3;
/// MODULATE2X: the hover SOLID layer's authored op (AMET key 5).
const EFFECT_HOVER_OP: u32 = 14;

/// Drops the appended hover pass: the LAST later pass, row 14, whose
/// slots sample only `appended`'s runtime plates, on a material whose
/// RESOLVED sort band is `0xB` (the other exempt case, first op 3, is
/// [`LayeredRecipe`]'s `exempt`). The pass build gives that layer its own
/// `DESTCOLOR/SRCCOLOR` pass after a blended row; drawn, it doubles `0.78 x`
/// the framebuffer over the whole card (`dst x 1.56`, a bright rectangle where
/// the hovered glow is). The game shows no light there.
pub fn drop_skipped_hover_pass(
    stages: &mut PartStages,
    resolved_band: u8,
    appended: &[AppendedLayer],
) -> bool {
    if resolved_band != EFFECT_EXEMPT_SORT {
        return false;
    }
    let Some(Ok(last)) = stages.later.last() else {
        return false;
    };
    let plates: Vec<u32> = appended.iter().filter_map(|l| l.texture).collect();
    let only_plates = !last.program.textures.is_empty()
        && last
            .program
            .textures
            .iter()
            .all(|t| t.is_some_and(|id| plates.contains(&id)));
    if last.op != EFFECT_HOVER_OP || !only_plates {
        return false;
    }
    stages.later.pop();
    stages.multi_pass = !stages.later.is_empty();
    true
}

/// The glow's pass in [`ps_effect_program`].
const GLOW_PASS: usize = 1;
/// The texture-op stage codes.
mod ps_effect_code {
    /// SELECTARG1.
    pub(super) const SELECT_ARG1: u32 = 0;
    /// MODULATE.
    pub(super) const MODULATE: u32 = 0xd;
    /// MODULATE2X.
    pub(super) const MODULATE_2X: u32 = 0xe;
    /// SELECTARG2 (the pass-through).
    pub(super) const SELECT_ARG2: u32 = 0x10;
    /// The alpha code when the effect layer's op is 7.
    pub(super) const ALPHA_OP_7: u32 = 0x15;
    /// Pass 0's blend row unless the material is sort 2 (row 0).
    pub(super) const PASS0_BLEND: u32 = 7;
}
/// Argument words (`Stage::args`).
mod ps_effect_args {
    /// Texture and diffuse, colour and alpha.
    pub(super) const TEX_DIFFUSE: u32 = 0xc03;
    /// Texture (colour and alpha) and TFACTOR (colour and alpha).
    pub(super) const TEX_TFACTOR: u32 = 0x303;
    /// Texture, colour and alpha.
    pub(super) const TEX: u32 = 3;
    /// Alpha texture.
    pub(super) const ALPHA_TEX: u32 = 2;
}
/// texFlags ORs into pass 1's stages.
const PS_EFFECT_PASS1_FLAGS: u32 = 0x8_0000;
/// The effect layer's op rewrites to 4 for pass 1's blend.
const PS_EFFECT_OP_3: u32 = 3;
/// What it becomes.
const PS_EFFECT_OP_3_AS: u32 = 4;
/// The effect layer's op that switches pass 1's alpha code.
const PS_EFFECT_OP_7: u32 = 7;
/// The layered effect flags bit 0: the effect colour (TFACTOR).
const EFFECT_FLAG_COLOUR: u32 = 0x1;

/// A glow's 3-layer material (a blob
/// material's layers 0 and 1, `base` its layer 1, plus one effect layer),
/// built by `eden_assets::material::stages::effect_program`. Layer 0 (the
/// blob's environment layer) is not used. Stage textures are layer indices (1 =
/// `base`, 2 = `effect`).
///
/// | | pass 0, stage 0 | pass 1, stage 0 | pass 1, stage 1 |
/// |---|---|---|---|
/// | texture | 1 | 2 | 1 |
/// | args | `0xc03` | `0x303` (colour flag) / `3` | `2` |
/// | colour | `0xd` (`0xe` under the mod2x latch) | `0xd` (colour flag) / `0` | `0x10` |
/// | alpha | `0xe` | `0x10` (`0x15` for op 7) | `0xe` |
/// | texFlags | base's | effect's `\| 0x80000` | base's `\| 0x80000` |
///
/// Pass blend ops `{7, effect op (3 -> 4)}`. Pass 0's mod2x choice and its
/// sort-2 row 0 are not modelled (Eden keeps the blob's DX9S pass 0).
///
/// # Errors
///
/// As `effect_program`.
pub fn ps_effect_program(
    base: &StageLayer,
    effect: &AppendedLayer,
    effect_flags: u32,
) -> Result<Vec<StagePass>, StageError> {
    use eden_assets::material::stages::{EffectStage, effect_program};
    use ps_effect_args as args;
    use ps_effect_code as code;
    let coloured = effect_flags & EFFECT_FLAG_COLOUR != 0;
    let effect_transform = if effect.tex_flags & TexFlags::TRANSFORM != 0 {
        StageTransform::Value(0)
    } else {
        StageTransform::None
    };
    let base_stage = |args: u32, colour_op: u32, flags: u32| EffectStage {
        args,
        colour_op,
        alpha_op: code::MODULATE_2X,
        tex_flags: base.tex_flags | flags,
        texture: 1,
        tex_coord: base.tex_coord,
        transform: base.transform,
    };
    let stages = [
        base_stage(args::TEX_DIFFUSE, code::MODULATE, 0),
        EffectStage {
            args: if coloured {
                args::TEX_TFACTOR
            } else {
                args::TEX
            },
            colour_op: if coloured {
                code::MODULATE
            } else {
                code::SELECT_ARG1
            },
            alpha_op: if effect.op == PS_EFFECT_OP_7 {
                code::ALPHA_OP_7
            } else {
                code::SELECT_ARG2
            },
            tex_flags: effect.tex_flags | PS_EFFECT_PASS1_FLAGS,
            texture: 2,
            tex_coord: effect.tex_coord,
            transform: effect_transform,
        },
        base_stage(args::ALPHA_TEX, code::SELECT_ARG2, PS_EFFECT_PASS1_FLAGS),
    ];
    let pass1_op = if effect.op == PS_EFFECT_OP_3 {
        PS_EFFECT_OP_3_AS
    } else {
        effect.op
    };
    effect_program(&[code::PASS0_BLEND, pass1_op], &[1, 2], &stages)
}

/// Material flag `0x800`: wrapped lambert, unconditional.
const MF_WRAP_LAMBERT: u32 = 0x800;
/// Shader flag bit 6: wrapped lambert...
const SF_WRAP_LAMBERT: u32 = 0x40;
/// ...unless bits 5/23/24 take the other arm of its if/else.
const SF_WRAP_PREEMPT: u32 = 0x0180_0020;
/// The mask put on the shader flags.
const SF_CTOR_MASK: u32 = 0xb381_b9fe;

/// Wrap-lambert from material flags `mf` and shader flags `sf`.
const fn wrap_lambert(mf: u32, sf: u32) -> bool {
    let sf = sf & SF_CTOR_MASK;
    mf & MF_WRAP_LAMBERT != 0 || (sf & SF_WRAP_PREEMPT == 0 && sf & SF_WRAP_LAMBERT != 0)
}

/// The wrap bits derived from a layered material's authored flags
/// `mf`: `(mf & 0x78) << 2` (bits 5 and 6), and `0x800000` / `0x1000000` for
/// `mf & 0x100000` / `0x200000`.
const fn layered_wrap_shader_flags(mf: u32) -> u32 {
    let low = (mf & 0x78) << 2;
    let high = if mf & 0x30_0000 == 0 {
        0
    } else if mf & 0x10_0000 != 0 {
        0x80_0000
    } else {
        0x100_0000
    };
    low | high
}

impl MaterialStages {
    /// Pass 0 under the map's mod2x latch.
    ///
    /// # Errors
    ///
    /// The [`PartStagesRefusal`]; [`PartStagesRefusal::NoMaterial`] when
    /// nothing was built.
    pub fn get(&self, mod2x: bool) -> Result<&PartStages, PartStagesRefusal> {
        let pair = self.0.as_deref().ok_or(PartStagesRefusal::NoMaterial)?;
        let chosen = if mod2x {
            pair.mod2x.as_ref().unwrap_or(&pair.plain)
        } else {
            &pair.plain
        };
        chosen.as_ref().map_err(|refusal| *refusal)
    }

    /// Whether either variant has a plate stage ([`PartStage::plate`]): an
    /// instance lightmap has somewhere to go.
    #[must_use]
    pub fn has_plate(&self) -> bool {
        self.0
            .iter()
            .flat_map(|pair| pair.programs())
            .any(|stages| stages.stages.iter().any(|stage| stage.plate))
    }

    /// Every texture file id either variant names, in any pass, for the
    /// decode set.
    pub fn texture_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.0
            .iter()
            .flat_map(|pair| pair.programs())
            .flat_map(|stages| {
                let later = stages
                    .later
                    .iter()
                    .filter_map(|pass| pass.as_ref().ok())
                    .flat_map(|pass| pass.program.textures.iter());
                stages.textures.iter().chain(later).flatten().copied()
            })
            .chain(
                self.dx9s()
                    .into_iter()
                    .flat_map(|technique| technique.textures.iter().flatten().copied()),
            )
    }

    /// The material's picked `DX9S` technique, when it is a binary material
    /// with one, or a layered one the client builds from a compiled-in
    /// pixel-shader `.amat` (`crate::layered_ps`, under the map's latch).
    #[must_use]
    pub fn dx9s(&self) -> Option<&Arc<crate::dx9s_material::Dx9sTechnique>> {
        if crate::layered_ps::map_mod2x() && self.4.is_some() {
            return self.4.as_ref();
        }
        self.1.as_ref()
    }

    /// The per-draw wrapped-lambert verdict: whether its directional
    /// light takes the wrapping prop VS.
    #[must_use]
    pub const fn wrap_lambert(&self) -> bool {
        self.2
    }

    /// Pass 0 alone: the same programs with no later passes. A mip-0 grass
    /// plant's material is the cluster's ONE stage, so its model's later passes
    /// are not drawn.
    #[must_use]
    pub fn first_pass_only(&self) -> Self {
        self.clone().edited(|stages| {
            stages.later.clear();
            stages.multi_pass = false;
        })
    }

    /// Both variants' built programs, each changed by `edit`.
    fn edited(mut self, edit: impl Fn(&mut PartStages)) -> Self {
        if let Some(pair) = self.0.as_mut() {
            let pair = Arc::make_mut(pair);
            for result in [Some(&mut pair.plain), pair.mod2x.as_mut()] {
                if let Some(Ok(stages)) = result {
                    edit(stages);
                }
            }
        }
        self
    }

    /// Both programs with the material's colour ramp, `track` (none: as is).
    #[must_use]
    fn with_tfactor_track(self, track: Option<TfactorTrack>) -> Self {
        match track {
            Some(track) => self.edited(|stages| stages.tfactor_track = Some(track.clone())),
            None => self,
        }
    }

    /// Both programs with the stages that sample one of `files` marked
    /// ([`one_level_textures`]).
    #[must_use]
    pub(crate) fn with_one_level(self, files: &BTreeSet<u32>) -> Self {
        if files.is_empty() {
            return self;
        }
        self.edited(|stages| stages.mark_one_level(files))
    }

    /// Wraps a built pair.
    #[must_use]
    pub fn from_pair(pair: StagesPair) -> Self {
        Self(Some(Arc::new(pair)), None, false, None, None)
    }

    /// These stages with the material's picked `DX9S` technique, when it has
    /// one (`crate::dx9s_material::technique`).
    #[must_use]
    pub fn with_dx9s(self, technique: Option<crate::dx9s_material::Dx9sTechnique>) -> Self {
        Self(self.0, technique.map(Arc::new), self.2, self.3, None)
    }

    /// These stages with a layered pixel-shader material's two techniques,
    /// `[latch clear, latch set]` (`crate::layered_ps`), when there are none
    /// already. A pair with only the latch-set half (the three-layer
    /// MODULATE2X technique) is kept for the latch.
    #[must_use]
    fn with_layered_ps(
        self,
        [plain, mod2x]: [Option<crate::dx9s_material::Dx9sTechnique>; 2],
    ) -> Self {
        if self.1.is_some() || (plain.is_none() && mod2x.is_none()) {
            return self;
        }
        Self(
            self.0,
            plain.map(Arc::new),
            self.2,
            self.3,
            mod2x.map(Arc::new),
        )
    }

    /// These stages with the wrapped-lambert verdict.
    #[must_use]
    fn with_wrap_lambert(self, wrap: bool) -> Self {
        Self(self.0, self.1, wrap, self.3, self.4)
    }

    /// These stages with the layered builder's inputs.
    #[must_use]
    fn with_recipe(self, recipe: LayeredRecipe) -> Self {
        Self(self.0, self.1, self.2, Some(Arc::new(recipe)), self.4)
    }

    /// Pass 0 of the material rebuilt with `appended` after its own layers,
    /// under the map's mod2x latch: a model effect (hover, damage flash), at
    /// most 16 layers in all. `None` where the base material stays: a binary
    /// material, an exempt one, or nothing appended. The base program's texture
    /// channels and colour ramp carry over.
    #[must_use]
    pub fn with_appended(
        &self,
        appended: &[AppendedLayer],
        mod2x: bool,
    ) -> Option<Result<PartStages, PartStagesRefusal>> {
        let recipe = self.3.as_deref()?;
        if recipe.exempt || appended.is_empty() {
            return None;
        }
        let mut layers = recipe.layers.clone();
        let mut ids = recipe.ids.clone();
        let mut blits = recipe.blits.clone();
        let room = MAX_MATERIAL_LAYERS.saturating_sub(layers.len());
        for layer in appended.iter().take(room) {
            layers.push(StageLayer {
                op: layer.op,
                tex_flags: layer.tex_flags,
                tex_coord: layer.tex_coord,
                transform: if layer.tex_flags & TexFlags::TRANSFORM != 0 {
                    StageTransform::Value(0)
                } else {
                    StageTransform::None
                },
                texture: u32::try_from(ids.len()).unwrap_or(u32::MAX),
            });
            ids.push(layer.texture);
            blits.push(None);
        }
        let halved = mod2x && promote_mod2x(&mut layers);
        let base = self.get(mod2x).ok();
        let uv_anims = base.and_then(|stages| stages.uv_anims.as_ref());
        let lowered = lower_blits(
            &layers,
            &by_layer(&ids),
            &by_layer(&blits),
            &layered_transform,
            halved,
        );
        let facts = (recipe.word0, layered_shader_flags(&layers), false);
        Some(
            settle_program(lowered, recipe.sets, facts, uv_anims).map(|mut stages| {
                stages.tfactor_track = base.and_then(|b| b.tfactor_track.clone());
                stages
            }),
        )
    }

    /// The hover glow of a layered pixel-shader (blob)
    /// material with one effect layer `appended`: the effect's pass 1, as a
    /// later pass behind the blob's own DX9S pass 0 (which Eden keeps).
    /// `effect_flags` is the effect's layered effect flags (bit 0: the effect
    /// colour, TFACTOR). `None` where there is no such pass: not a blob, an
    /// exempt material, or not exactly 2 + 1 layers.
    #[must_use]
    pub fn layered_ps_glow(
        &self,
        appended: &[AppendedLayer],
        effect_flags: u32,
    ) -> Option<Result<LaterPass, LaterRefusal>> {
        let recipe = self.3.as_deref()?;
        self.dx9s()?;
        let ([_, base], [effect]) = (recipe.layers.as_slice(), appended) else {
            return None;
        };
        if recipe.exempt {
            return None;
        }
        let passes = ps_effect_program(base, effect, effect_flags).ok()?;
        let pass = passes.get(GLOW_PASS)?;
        let mut ids = recipe.ids.clone();
        ids.push(effect.texture);
        let mut blits = recipe.blits.clone();
        blits.push(None);
        let lowering = Lowering {
            texture_of: &by_layer(&ids),
            blit_of: &by_layer(&blits),
            transform_of: &layered_transform,
            tfactor_halved: false,
        };
        Some(lower_later(GLOW_PASS, pass, &lowering))
    }

    /// `plain` alone, no mod2x variant: a fixture for other modules' tests.
    #[cfg(test)]
    pub(crate) fn of_plain(plain: PartStages) -> Self {
        Self::from_pair(StagesPair {
            plain: Ok(plain),
            mod2x: None,
        })
    }
}

/// The `.dat` files a model loads with one level and no mip chain: those of
/// its layered materials that carry the bit
/// (`eden_assets::material::MaterialFlags::one_level`) or that a particle
/// cloud draws with (`clouds`, the clouds' material indices); `file_of` names
/// a texture index's file. A far particle then never samples a level so small
/// that its clear border is gone.
///
/// A texture is loaded once per model, so the first layered material naming
/// it decides for all; the binary materials load after them and ask for the
/// whole chain.
#[must_use]
pub(crate) fn one_level_textures(
    layered: &LayeredMaterials,
    file_of: &dyn Fn(u8) -> Option<u32>,
    clouds: &BTreeSet<u32>,
) -> BTreeSet<u32> {
    let mut seen = BTreeSet::new();
    let mut files = BTreeSet::new();
    for (material, index) in layered.materials.iter().zip(0_u32..) {
        let one_level = material.flags.one_level() || clouds.contains(&index);
        for layer in layered.layers_of(material) {
            // A blit layer's texture is held by its blit slot, any other's by
            // its table index.
            let blit = eden_assets::composite::blit_slot_for(layer.combine)
                .map(eden_assets::composite::TexBlitId::index);
            let held = blit.ok_or(layer.texture.index);
            if seen.insert(held) && one_level {
                files.extend(file_of(layer.texture.index));
            }
        }
    }
    files
}

/// [`material_stages`] for one geoset of `load_model_parts`, at LOD 0.
#[allow(
    clippy::ref_option,
    reason = "the call site in `load_model_parts` fits one line this way"
)]
pub(crate) fn of(
    materials: &Option<MaterialSection>,
    textures: &Option<TextureTable<'_>>,
    binary_amats: &[crate::geometry::BinaryAmat],
    geoset: &eden_assets::model::Geoset<'_>,
    uv_anims: Option<&UvAnims>,
) -> MaterialStages {
    of_material(
        materials,
        textures,
        binary_amats,
        (
            geoset.material(),
            &geoset.mesh_desc(eden_assets::model::Lod::L0),
        ),
        uv_anims,
    )
}

/// [`of`] for a part named by its material and mesh: a geoset, or a cloth
/// piece (`crate::geometry::cloth_part`).
#[allow(
    clippy::ref_option,
    reason = "the call sites in `load_model_parts` fit one line this way"
)]
pub(crate) fn of_material(
    materials: &Option<MaterialSection>,
    textures: &Option<TextureTable<'_>>,
    binary_amats: &[crate::geometry::BinaryAmat],
    (material, desc): (MaterialIndex, &MeshDesc),
    uv_anims: Option<&UvAnims>,
) -> MaterialStages {
    material_stages(
        materials.as_ref(),
        textures.as_ref(),
        &|j| {
            binary_amats
                .get(j)
                .map_or(BinaryStageInputs::NONE, binary_inputs)
        },
        material,
        desc,
        uv_anims,
    )
    .with_dx9s(crate::dx9s_material::technique(
        materials.as_ref(),
        textures.as_ref(),
        binary_amats,
        (material, uv_anims),
    ))
    .with_layered_ps([false, true].map(|mod2x| {
        crate::dx9s_material::layered_technique(
            materials.as_ref(),
            textures.as_ref(),
            (material, uv_anims),
            mod2x,
        )
    }))
    .with_wrap_lambert(wrap_verdict(
        materials.as_ref(),
        &|j| {
            binary_amats
                .get(j)
                .map_or(0, |amat| binary_inputs(amat).shader_flags)
        },
        material,
    ))
    .with_tfactor_track(tfactor_track(materials.as_ref(), material, uv_anims))
}

/// What a binary material's `.amat` gives the stage builder.
#[derive(Debug, Clone, Default)]
pub struct BinaryStageInputs {
    /// The `GRSN` layers (`None` = not read).
    pub grsn: Option<Arc<[StageLayer]>>,
    /// The file has a `DX9S` technique: the later passes are
    /// [`LaterRefusal::Dx9s`].
    pub dx9s: bool,
    /// `GRMT` shader flags (`Grmt::shader_flags`), 0 when refused.
    pub shader_flags: u32,
}

/// What one binary material's `.amat` gives the builder: its `GRSN` layers,
/// whether it has a `DX9S` technique (a `DX9S` pass-0 cull word was read),
/// and its accepted `GRMT` shader flags.
fn binary_inputs(amat: &crate::geometry::BinaryAmat) -> BinaryStageInputs {
    BinaryStageInputs {
        grsn: amat.layers.clone(),
        dx9s: amat.dx9s_cull.is_some(),
        shader_flags: amat
            .grmt
            .filter(eden_assets::material::amat::Grmt::accepted)
            .map_or(0, |grmt| grmt.shader_flags()),
    }
}

impl BinaryStageInputs {
    /// Nothing read.
    pub const NONE: Self = Self {
        grsn: None,
        dx9s: false,
        shader_flags: 0,
    };
}

/// The material flag `0x40`: pass `p >= 1` keeps `LESSEQUAL` instead of `EQUAL`.
const MF_LATER_LESSEQUAL: u32 = 0x40;

/// Shader flag `0x40000000`: pass `p >= 1` takes `DEPTHBIAS = -p / 65535`. Layered: any layer's
/// runtime texFlags `0x400000`; binary: `GRMT` bit `0x10`.
const SF_LATER_DEPTH_BIAS: u32 = 0x4000_0000;

/// The runtime texFlags reversed bit, which sets [`SF_LATER_DEPTH_BIAS`] on a
/// layered shader.
const TEXFLAG_REVERSED: u32 = 0x40_0000;

/// Builds a geoset's [`MaterialStages`]. `binary` is a binary material's
/// [`BinaryStageInputs`] by binary index; `desc` says which UV sets the
/// vertex carries; `uv_anims` is the model's texture-animation channels
/// (every pass's program carries them).
///
/// A binary stage's transform: the `GRSN` transform word `e`, `-1` or
/// `(e & 0xFF) >= count` is none, else `table[e & 0xFF]`, the table being the
/// material's UV-animation entries, each resolved from its hash (`uv_channel`),
/// the material's own run by the running sum of `uv_anim_count`.
#[must_use]
pub fn material_stages(
    materials: Option<&MaterialSection>,
    textures: Option<&TextureTable<'_>>,
    binary: &dyn Fn(usize) -> BinaryStageInputs,
    index: MaterialIndex,
    desc: &MeshDesc,
    uv_anims: Option<&UvAnims>,
) -> MaterialStages {
    let sets = [
        desc.texcoord0_offset.is_some(),
        desc.texcoord1_offset.is_some(),
        desc.texcoord2_offset.is_some(),
        desc.texcoord3_offset.is_some(),
    ];
    let checked = |result: Result<PartStages, PartStagesRefusal>, facts: (u32, u32, bool)| {
        settle_program(result, sets, facts, uv_anims)
    };
    let Some(section) = materials else {
        return MaterialStages::from_pair(StagesPair {
            plain: Err(PartStagesRefusal::NoMaterial),
            mod2x: None,
        });
    };
    let i = usize::from(index.0);
    if let Some(material) = section.layered.materials.get(i) {
        let own = section.layered.layers_of(material);
        let ids: Vec<Option<u32>> = own
            .iter()
            .map(|l| file_id(textures, l.texture.index))
            .collect();
        let blits = layer_blits(own.iter().map(|l| l.combine));
        let blit = by_layer(&blits);
        let generated_slot =
            uv_anims.map_or(0, |a| u32::try_from(a.anims.len()).unwrap_or(u32::MAX));
        let mut layers = layered_layers(&section.layered, material, generated_slot);
        resolve_layered_slots(&mut layers, own.iter().map(|l| l.tex_transform), uv_anims);
        let facts = (material.flags.word0, layered_shader_flags(&layers), false);
        let lowered = |layers: &[StageLayer], halved: bool| {
            lower_blits(layers, &by_layer(&ids), &blit, &layered_transform, halved)
        };
        let plain = checked(lowered(&layers, false), facts);
        let mut promoted = layers.clone();
        let mod2x = promote_mod2x(&mut promoted).then(|| checked(lowered(&promoted, true), facts));
        let exempt = material.sort_band.map(SortBand::get) == Some(EFFECT_EXEMPT_SORT)
            || layers.first().is_some_and(|l| l.op == EFFECT_EXEMPT_OP);
        return MaterialStages::from_pair(StagesPair { plain, mod2x }).with_recipe(LayeredRecipe {
            layers,
            // The lookups (opaque borrows) live to the end of the scope.
            ids: ids.clone(),
            blits: blits.clone(),
            word0: material.flags.word0,
            sets,
            exempt,
        });
    }
    let Some(j) = i.checked_sub(section.layered.materials.len()) else {
        return MaterialStages::default();
    };
    let Some(material) = section.binary.materials.get(j) else {
        return MaterialStages::from_pair(StagesPair {
            plain: Err(PartStagesRefusal::NoMaterial),
            mod2x: None,
        });
    };
    let own = section.binary.layers_of(material);
    let ids: Vec<Option<u32>> = own
        .iter()
        .map(|l| file_id(textures, l.texture.index))
        .collect();
    let blits = layer_blits(own.iter().map(|l| l.combine));
    let blit = by_layer(&blits);
    let table = binary_uv_table(section, j);
    let transform_of = |transform: StageTransform| binary_transform(&table, transform, uv_anims);
    let inputs = binary(j);
    let plain = match &inputs.grsn {
        Some(layers) => checked(
            lower_blits(layers, &by_layer(&ids), &blit, &transform_of, false),
            (material.flags.word0, inputs.shader_flags, inputs.dx9s),
        ),
        None => Err(PartStagesRefusal::NoGrsn),
    };
    MaterialStages::from_pair(StagesPair { plain, mod2x: None })
}

/// Material `index`'s per-draw wrapped-lambert verdict ([`wrap_lambert`]): a
/// layered material's from its authored flags, a binary one's from
/// `binary_shader_flags` (binary material `j`'s accepted `GRMT` shader flags,
/// the wrap bits taken unchanged).
fn wrap_verdict(
    materials: Option<&MaterialSection>,
    binary_shader_flags: &dyn Fn(usize) -> u32,
    index: MaterialIndex,
) -> bool {
    let Some(section) = materials else {
        return false;
    };
    let i = usize::from(index.0);
    if let Some(material) = section.layered.materials.get(i) {
        let mf = material.flags.word0;
        return wrap_lambert(mf, layered_wrap_shader_flags(mf));
    }
    i.checked_sub(section.layered.materials.len())
        .and_then(|j| Some((section.binary.materials.get(j)?, j)))
        .is_some_and(|(material, j)| wrap_lambert(material.flags.word0, binary_shader_flags(j)))
}

/// Material `index`'s colour ramp in `uv_anims` ([`TfactorTrack::of`]): a
/// layered material's when its pixel-shader byte is 0, a binary one's always.
fn tfactor_track(
    materials: Option<&MaterialSection>,
    index: MaterialIndex,
    uv_anims: Option<&UvAnims>,
) -> Option<TfactorTrack> {
    let section = materials?;
    let i = usize::from(index.0);
    if let Some(material) = section.layered.materials.get(i) {
        return TfactorTrack::of(
            uv_anims,
            material.unknown_word,
            material.flags.word1,
            material.pixel_shader.get() == 0,
        );
    }
    let material = section
        .binary
        .materials
        .get(i.checked_sub(section.layered.materials.len())?)?;
    TfactorTrack::of(uv_anims, material.unknown_word, material.flags.word1, true)
}

/// A layered shader's flags as far as a later pass reads them: any layer's
/// [`TEXFLAG_REVERSED`] sets [`SF_LATER_DEPTH_BIAS`].
fn layered_shader_flags(layers: &[StageLayer]) -> u32 {
    if layers
        .iter()
        .any(|layer| layer.tex_flags & TEXFLAG_REVERSED != 0)
    {
        SF_LATER_DEPTH_BIAS
    } else {
        0
    }
}

/// Binary material `j`'s UV-animation table: its own run of the section's
/// entries (by the running sum of `uv_anim_count`), each entry's two words
/// `(word0, hash)` (the file's first array and its second, the channel hash),
/// which [`uv_channel`] resolves to a slot.
pub(crate) fn binary_uv_table(section: &MaterialSection, j: usize) -> Vec<(u32, u32)> {
    let uv_start: usize = section
        .binary
        .materials
        .iter()
        .take(j)
        .map(|m| usize::from(m.uv_anim_count))
        .sum();
    let count = section
        .binary
        .materials
        .get(j)
        .map_or(0, |m| usize::from(m.uv_anim_count));
    section
        .binary
        .uv_anims
        .iter()
        .skip(uv_start)
        .take(count)
        .map(|entry| (entry.unknown_0, entry.unknown_1))
        .collect()
}

/// What a material tells every one of its later passes.
#[derive(Debug, Clone, Copy)]
struct MaterialFacts<'a> {
    /// The material flags (the depth comparison).
    mf: u32,
    /// The shader flags (the depth-bias bit).
    sf: u32,
    /// The material has a `DX9S` technique.
    dx9s: bool,
    /// The model's texture-animation channels.
    uv_anims: Option<&'a UvAnims>,
}

/// The material-level facts every later pass takes: a `DX9S` material's are
/// [`LaterRefusal::Dx9s`]; one sampling a UV set the vertex lacks
/// (`missing`) refuses itself; the rest get their comparison from the material
/// flags, the depth-bias bit from the shader flags, and the model's UV channels
/// (the scroll reaches every pass). A lowered program checked against the
/// mesh's UV `sets`: pass 0 sampling a set the vertex lacks refuses the whole
/// program, a later pass refuses itself ([`settle_later`]); `uv_anims` rides
/// along.
fn settle_program(
    result: Result<PartStages, PartStagesRefusal>,
    sets: [bool; 4],
    (mf, sf, dx9s): (u32, u32, bool),
    uv_anims: Option<&UvAnims>,
) -> Result<PartStages, PartStagesRefusal> {
    let missing = |stages: &[PartStage]| {
        stages.iter().any(|stage| {
            stage.slot.is_some()
                && matches!(stage.tex_coord, PartTexCoord::Uv(n)
                    if !sets.get(usize::from(n)).copied().unwrap_or(false))
        })
    };
    result.and_then(|mut stages| {
        if missing(&stages.stages) {
            return Err(PartStagesRefusal::UvSetMissing);
        }
        stages.uv_anims = uv_anims.cloned();
        settle_later(
            &mut stages.later,
            &missing,
            MaterialFacts {
                mf,
                sf,
                dx9s,
                uv_anims,
            },
        );
        Ok(stages)
    })
}

fn settle_later(
    later: &mut [Result<LaterPass, LaterRefusal>],
    missing: &dyn Fn(&[PartStage]) -> bool,
    facts: MaterialFacts<'_>,
) {
    for pass in later {
        if facts.dx9s {
            *pass = Err(LaterRefusal::Dx9s);
            continue;
        }
        if pass
            .as_ref()
            .is_ok_and(|later| missing(&later.program.stages))
        {
            *pass = Err(LaterRefusal::Lower(PartStagesRefusal::UvSetMissing));
        }
        if let Ok(later) = pass {
            later.depth_equal = facts.mf & MF_LATER_LESSEQUAL == 0;
            later.depth_bias = facts.sf & SF_LATER_DEPTH_BIAS != 0;
            later.program.uv_anims = facts.uv_anims.cloned();
        }
    }
}

fn file_id(textures: Option<&TextureTable<'_>>, index: u8) -> Option<u32> {
    textures?.file_id(index).map(FileId::get)
}

/// The plate's blit slot ([`PartStage::plate`]): 3, the prop lightmap's
/// (`eden_assets::composite::blit_slot_for`, the `+1`-biased combine byte).
const BLIT_PLATE: u8 = 3;

/// Each layer's composite blit slot (`blit_slot_for`), by layer index.
fn layer_blits(
    combines: impl Iterator<Item = eden_assets::material::types::CombineOp>,
) -> Vec<Option<u8>> {
    combines
        .map(|combine| {
            eden_assets::composite::blit_slot_for(combine)
                .and_then(|slot| u8::try_from(slot.index()).ok())
        })
        .collect()
}

/// `values` by layer index, as the builder asks.
fn by_layer<T: Copy>(values: &[Option<T>]) -> impl Fn(u32) -> Option<T> + '_ {
    |layer| {
        usize::try_from(layer)
            .ok()
            .and_then(|l| values.get(l).copied())
            .flatten()
    }
}

/// A binary stage's transform through the material's UV-animation `table`
/// (`-1` or `(e & 0xFF) >= count` is none, else `table[e & 0xFF]`; the draw
/// reads slot `& 0xFF`).
fn binary_transform(
    table: &[(u32, u32)],
    transform: StageTransform,
    anims: Option<&UvAnims>,
) -> Option<u8> {
    match transform {
        StageTransform::TableIndex(e) => usize::try_from(e & 0xFF)
            .ok()
            .and_then(|t| table.get(t))
            .and_then(|&entry| uv_channel(entry, anims)),
        StageTransform::None | StageTransform::Value(_) => None,
    }
}

/// A binary UV-animation table entry's texture-matrix slot:
/// - a non-zero hash: the first channel whose id it is, else slot 0;
/// - a zero hash: a slot past the channels. With word0 bit 0 clear it is
///   the identity the model sets at slot `channel count`: no animation, `None`.
///
/// A zero hash falling back to slot 0 would give the Ch4 aurora's still layer
/// channel 0, its fastest scroll. Not modelled: word0 bit 0 with a zero hash
/// picks the generated bias slot (`u/2 + 1/2`, `1/2 - v/2`); it draws
/// unanimated here.
pub(crate) fn uv_channel((_word0, hash): (u32, u32), anims: Option<&UvAnims>) -> Option<u8> {
    if hash == 0 {
        return None;
    }
    let anims = anims.filter(|anims| !anims.anims.is_empty())?;
    let at = anims
        .anims
        .iter()
        .position(|anim| anim.id == hash)
        .unwrap_or(0);
    u8::try_from(at).ok()
}

/// A layered `TRANSFORM` layer's texture-matrix slot is the index of
/// the model's channel whose id its disk array 3 names; no id, or an id no channel
/// carries, keeps slot 0. `layered_layers` hands every such layer `Value(0)`; a
/// generated layer's `Value(channel count)` is never 0 while a channel exists, and
/// with none the lookup gives 0 too.
fn resolve_layered_slots(
    layers: &mut [StageLayer],
    ids: impl IntoIterator<Item = u32>,
    anims: Option<&UvAnims>,
) {
    for (layer, id) in layers.iter_mut().zip(ids) {
        if layer.transform == StageTransform::Value(0) {
            layer.transform = StageTransform::Value(layered_slot(id, anims));
        }
    }
}

/// The index of the first channel whose id is `id` (`0` names none), else 0
/// ([`resolve_layered_slots`]).
fn layered_slot(id: u32, anims: Option<&UvAnims>) -> u32 {
    anims
        .filter(|_| id != 0)
        .and_then(|anims| anims.anims.iter().position(|anim| anim.id == id))
        .and_then(|at| u32::try_from(at).ok())
        .unwrap_or(0)
}

/// The layered dialect's transform: the value is the slot.
fn layered_transform(transform: StageTransform) -> Option<u8> {
    match transform {
        StageTransform::Value(v) => u8::try_from(v).ok(),
        StageTransform::None | StageTransform::TableIndex(_) => None,
    }
}

/// Builds `layers` and lowers pass 0.
///
/// # Errors
///
/// Any [`PartStagesRefusal`] but `NoMaterial` / `NoGrsn`.
pub fn lower(
    layers: &[StageLayer],
    texture_of: &dyn Fn(u32) -> Option<u32>,
    tfactor_halved: bool,
) -> Result<PartStages, PartStagesRefusal> {
    lower_blits(
        layers,
        texture_of,
        &|_| None,
        &layered_transform,
        tfactor_halved,
    )
}

/// Builds `layers` and lowers every pass, resolving each stage's transform to
/// a model texture-matrix slot with `transform_of` ([`PartStage::transform`])
/// and taking each layer's composite blit slot from `blit_of`
/// ([`PartStage::blit`]); slot 3 is the plate.
///
/// # Errors
///
/// Any [`PartStagesRefusal`] but `NoMaterial` / `NoGrsn`.
pub fn lower_blits(
    layers: &[StageLayer],
    texture_of: &dyn Fn(u32) -> Option<u32>,
    blit_of: &dyn Fn(u32) -> Option<u8>,
    transform_of: &dyn Fn(StageTransform) -> Option<u8>,
    tfactor_halved: bool,
) -> Result<PartStages, PartStagesRefusal> {
    let passes = build_program(layers, MAX_STAGE_BUDGET).map_err(PartStagesRefusal::Build)?;
    let pass = passes
        .first()
        .ok_or(PartStagesRefusal::Build(StageError::NoLayers))?;
    let (stages, textures) = lower_pass(pass, texture_of, blit_of, transform_of)?;
    let lowering = Lowering {
        texture_of,
        blit_of,
        transform_of,
        tfactor_halved,
    };
    let later = passes
        .iter()
        .enumerate()
        .skip(1)
        .map(|(k, pass)| lower_later(k, pass, &lowering))
        .collect();
    Ok(PartStages {
        stages,
        textures,
        multi_pass: passes.len() > 1,
        tfactor_halved,
        uv_anims: None,
        tfactor_track: None,
        later,
    })
}

/// The resolvers [`lower_blits`] lowers every pass with.
struct Lowering<'a> {
    texture_of: &'a dyn Fn(u32) -> Option<u32>,
    blit_of: &'a dyn Fn(u32) -> Option<u8>,
    transform_of: &'a dyn Fn(StageTransform) -> Option<u8>,
    tfactor_halved: bool,
}

/// Pass `k >= 1` as a [`LaterPass`], or why it draws nothing: trapped, no
/// final op to name its blend row, or not lowerable.
fn lower_later(
    k: usize,
    pass: &StagePass,
    lowering: &Lowering<'_>,
) -> Result<LaterPass, LaterRefusal> {
    if pass.is_trapped() {
        return Err(LaterRefusal::Trapped);
    }
    let op = pass.blend_op().ok_or(LaterRefusal::NoFinalOp)?;
    let (stages, textures) = lower_pass(
        pass,
        lowering.texture_of,
        lowering.blit_of,
        lowering.transform_of,
    )
    .map_err(LaterRefusal::Lower)?;
    let body = pass.stages.get(..pass.stages.len().saturating_sub(1));
    Ok(LaterPass {
        index: u8::try_from(k).unwrap_or(u8::MAX),
        program: PartStages {
            stages,
            textures,
            multi_pass: false,
            tfactor_halved: lowering.tfactor_halved,
            uv_anims: None,
            tfactor_track: None,
            later: Vec::new(),
        },
        op,
        sharp_cutout: body
            .unwrap_or_default()
            .iter()
            .rev()
            .find(|stage| stage.alpha_op != OP_PASSTHROUGH)
            .is_some_and(|stage| stage.tex_flags & TexFlags::SHARP_CUTOUT != 0),
        // `material_stages` sets both from the material's flags.
        depth_equal: true,
        depth_bias: false,
    })
}

/// One pass without its final stage: the lowered stages and their slots.
fn lower_pass(
    pass: &StagePass,
    texture_of: &dyn Fn(u32) -> Option<u32>,
    blit_of: &dyn Fn(u32) -> Option<u8>,
    transform_of: &dyn Fn(StageTransform) -> Option<u8>,
) -> Result<(Vec<PartStage>, Vec<Option<u32>>), PartStagesRefusal> {
    let body = pass
        .stages
        .get(..pass.stages.len().saturating_sub(1))
        .unwrap_or_default();
    let mut textures: Vec<Option<u32>> = Vec::new();
    let mut slot_blits: Vec<Option<u8>> = Vec::new();
    let mut stages = Vec::with_capacity(body.len());
    for stage in body {
        let colour = channel(stage.colour_op, stage.colour_args())?;
        let alpha = if stage.alpha_op == OP_PASSTHROUGH {
            PASS_THROUGH
        } else {
            channel(stage.alpha_op, stage.alpha_args())?
        };
        let blit = stage.texture.and_then(blit_of);
        let plate = blit == Some(BLIT_PLATE);
        let slot = match stage.texture {
            None => None,
            Some(layer) => {
                let id = texture_of(layer);
                // A blit layer's slot is its own: an instance's lightmap or
                // a composite atlas replaces it alone.
                let at = if let Some(at) = textures
                    .iter()
                    .zip(&slot_blits)
                    .position(|(t, b)| *t == id && *b == blit)
                {
                    at
                } else {
                    textures.push(id);
                    slot_blits.push(blit);
                    textures.len().saturating_sub(1)
                };
                if at >= MAX_SLOTS {
                    return Err(PartStagesRefusal::TooManyTextures);
                }
                Some(u8::try_from(at).map_err(|_| PartStagesRefusal::TooManyTextures)?)
            }
        };
        let tex_coord = match stage.tex_coord {
            StageTexCoord::None => PartTexCoord::Uv(0),
            StageTexCoord::Uv(n) if n <= 3 => {
                PartTexCoord::Uv(u8::try_from(n).map_err(|_| PartStagesRefusal::UvSet)?)
            }
            StageTexCoord::Uv(_) => return Err(PartStagesRefusal::UvSet),
            StageTexCoord::Generated(g) => PartTexCoord::Generated(g),
        };
        stages.push(PartStage {
            colour,
            alpha,
            slot,
            tex_coord,
            plate,
            blit,
            transform: stage.texture.and_then(|_| transform_of(stage.transform)),
            matrix: !matches!(stage.transform, StageTransform::None),
            address: if stage.texture.is_some() {
                StageAddress::of_tex_flags(stage.tex_flags)
            } else {
                StageAddress::WRAP
            },
        });
    }
    Ok((stages, textures))
}

/// One channel through `GR_TEXOP_TO_D3D`: swap, then arg1's complement.
fn channel(op: u32, args: (StageArgRef, StageArgRef)) -> Result<PartChannel, PartStagesRefusal> {
    let row = texop_row(op).ok_or(PartStagesRefusal::OpOutOfTable)?;
    let (a1, a2) = if row.swap_args {
        (args.1, args.0)
    } else {
        args
    };
    let mut first = arg(a1);
    first.complement |= row.complement_arg1;
    Ok(PartChannel {
        d3d_op: row.d3d_op,
        arg1: first,
        arg2: arg(a2),
    })
}

const fn arg(a: StageArgRef) -> PartArgRef {
    PartArgRef {
        source: match a.source {
            StageArg::Texture => PartArg::Texture,
            StageArg::Current => PartArg::Current,
            StageArg::Diffuse => PartArg::Diffuse,
            StageArg::TFactor => PartArg::TFactor,
        },
        complement: a.complement,
    }
}

#[cfg(test)]
mod tests;
