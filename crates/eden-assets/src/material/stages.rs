//! The texture-stage program a material draws with: the stage pass builder and
//! the pass build post-fixup, for both material dialects.
//!
//! A game material is not "a texture and a blend mode". It is up to eight
//! **passes**, each a D3D9 texture-stage chain of up to seven stages ending in
//! one textureless **final stage** whose colour op is the pass's framebuffer
//! blend row (`BLEND_TABLE`) and whose alpha op is `0x18`. This module
//! reproduces the client's construction of that chain from a material's
//! per-layer ops and flags, and stops there: it names no renderer type and
//! resolves no texture (the renderer's
//! seam is described in [`Stage`]).
//!
//! # Parser questions
//!
//! * **Minimum valid input:** one layer. A material with none is refused
//!   ([`StageError::NoLayers`]); the client stops on a layer past the count.
//! * **Maximum allocation:** at most 8 passes of at most 7 stages — 56 small
//!   records — whatever the input says, because [`MAX_LAYERS`], the stage
//!   budget and [`MAX_PASSES`] are all checked before anything grows. The
//!   `GRSN` reader copies at most `6 × 4 × count` bytes that
//!   [`Cursor::window`] has already proved present.
//! * **Truncation, unknown version, invalid offset:** every place the client
//!   would *refuse* is a named [`StageError`], so a refusal says which of the
//!   client's invariants the data broke. Nothing partial is returned.

use eden_core::{Cursor, CursorError};

use super::amat::{AMAT_MAGIC, AMAT_VERSION, GRSN_TAG, remap_op};
use super::flags::TexFlags;
use super::layered::{LayeredMaterial, LayeredMaterials};
use super::types::TexCoordSource;

/// The most layers a material may have. The client allows at most 15 in a
/// layered material; the builder's layer masks are 32-bit, and nothing in
/// retail comes close.
pub const MAX_LAYERS: usize = 15;

/// The most passes a material builds. The D3D9 stage's pass build
/// stops past pass 7.
pub const MAX_PASSES: usize = 8;

/// The largest per-pass stage budget: `min(caps.MaxTextureBlendStages + 1, 7)`.
/// A D3D9 device with eight stages gets exactly this.
pub const MAX_STAGE_BUDGET: usize = 7;

/// A stage op that passes the accumulator through: `SELECTARG2`, arg2 =
/// `CURRENT`. Written as the ALPHA op wherever the builder decides the
/// stage must not touch alpha.
pub const OP_PASSTHROUGH: u32 = 0x10;

/// The flags decode's "no op bits" code, and the final stage's alpha op.
pub const OP_PLAIN: u32 = 0x18;

/// The client's reverse of each authored texture-stage op, `24` =
/// none.
pub const GR_TEXOP_REVERSE: [u32; 16] =
    [0, 18, 17, 3, 20, 19, 6, 22, 21, 10, 9, 12, 11, 13, 14, 24];

/// The client's table of ops a group may repeat — `{3, 4, 6, 13}`.
pub const GROUP_REPEATABLE: [bool; 16] = [
    false, false, false, true, true, false, true, false, false, false, false, false, false, true,
    false, false,
];

/// The client's table of ops that commute — `{3, 13}`.
pub const GROUP_COMMUTATIVE: [bool; 16] = [
    false, false, false, true, false, false, false, false, false, false, false, false, false, true,
    false, false,
];

/// One row of the stage-op → Direct3D translate table:
/// `{D3DTEXTUREOP, arg swap, arg1 complement}`. `D3DTOP_DISABLE` (1) rows are
/// the client's trap: a stage with such an op makes the multitexture stage
/// translation fail and the pass draw nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TexOpRow {
    /// The `D3DTEXTUREOP` the stage op becomes.
    pub d3d_op: u32,
    /// Whether arg1 and arg2 swap slots (rows 19 and 22, and [`PLAIN_ROW`]).
    pub swap_args: bool,
    /// Whether arg1 is complemented by default (row 15).
    pub complement_arg1: bool,
}

/// The client's translate table, one row per stage op below `GR_TEXOPS`;
/// see [`TexOpRow`]. [`texop_row`] adds [`PLAIN_ROW`] for [`OP_PLAIN`].
pub const GR_TEXOP_TO_D3D: [TexOpRow; 24] = {
    /// A row: the D3D op, whether the args swap, whether arg1 is complemented.
    const fn row(d3d_op: u32, swap_args: bool, complement_arg1: bool) -> TexOpRow {
        TexOpRow {
            d3d_op,
            swap_args,
            complement_arg1,
        }
    }
    [
        row(2, false, false),
        row(1, false, false),
        row(1, false, false),
        row(7, false, false),
        row(1, false, false),
        row(18, false, false),
        row(11, false, false),
        row(13, false, false),
        row(1, false, false),
        row(1, false, false),
        row(1, false, false),
        row(15, false, false),
        row(1, false, false),
        row(4, false, false),
        row(5, false, false),
        row(4, false, true),
        row(3, false, false),
        row(1, false, false),
        row(1, false, false),
        row(18, true, false),
        row(1, false, false),
        row(16, false, false),
        row(16, true, false),
        row(22, false, false),
    ]
};

/// **Eden's own** row for [`OP_PLAIN`], the op past the client's table that
/// the final stage's alpha takes: `SELECTARG1` with the args swapped, so the
/// stage selects its second argument.
pub const PLAIN_ROW: TexOpRow = TexOpRow {
    d3d_op: 2,
    swap_args: true,
    complement_arg1: false,
};

/// The translate row of stage op `op`: [`GR_TEXOP_TO_D3D`], or [`PLAIN_ROW`]
/// for [`OP_PLAIN`]; `None` past both.
#[must_use]
pub fn texop_row(op: u32) -> Option<TexOpRow> {
    if op == OP_PLAIN {
        return Some(PLAIN_ROW);
    }
    usize::try_from(op)
        .ok()
        .and_then(|i| GR_TEXOP_TO_D3D.get(i))
        .copied()
}

// The runtime texFlags bits the builder and the fixup read (the layout both
// dialects decode into; `flags.rs`).
const F_OP_ADD: u32 = 0x1;
const F_OP_MODULATE: u32 = 0x2;
const F_OP_MODULATE2X: u32 = 0x4;
const F_COLOUR_TFACTOR: u32 = 0x8;
const F_ALPHA_TFACTOR: u32 = 0x10;
const F_COLOUR_DIFFUSE: u32 = 0x20;
const F_ALPHA_DIFFUSE: u32 = 0x40;
const F_B19: u32 = 0x8_0000;
const F_DXTL: u32 = 0x10_0000;
const F_IDENTITY: u32 = 0x20_0000;
const F_REVERSED: u32 = 0x40_0000;

/// The texcoord a stage samples with.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StageTexCoord {
    /// A textureless stage: the fixup writes `0x7FFF_FFFF`.
    None,
    /// The mesh's UV set at this index.
    Uv(u32),
    /// A generated coordinate, `-1`, `-2` or `-3` (camera-space position,
    /// normal, reflection; the value is the client's).
    Generated(i8),
}

/// Where a stage's texture transform comes from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StageTransform {
    /// No transform (`0xFFFF_FFFF`): textureless stages, layered layers
    /// without [`TexFlags::TRANSFORM`], and binary layers whose `GRSN` entry
    /// says none.
    None,
    /// Layered: for a layer carrying [`TexFlags::TRANSFORM`], the client uses the index
    /// of the channel whose id disk array 3 names. [`layered_layers`] emits `0` and the
    /// caller resolves the id (`eden_client::part_stages`).
    Value(u32),
    /// Binary: an index into the material's texture-transform table — built
    /// from the model's UV-animation records. Resolving it is the caller's.
    TableIndex(u32),
}

/// One texture stage of one pass, after the client's post-fixup: exactly what
/// the D3D9 translator reads.
///
/// The ops are **game stage codes**, not `D3DTEXTUREOP`s — look them up in
/// [`GR_TEXOP_TO_D3D`]. The last stage of a [`StagePass`] is the final stage:
/// its `colour_op` is the pass's blend row and its `alpha_op` is
/// [`OP_PLAIN`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Stage {
    /// The packed argument word. Colour selectors on even bits, alpha on odd:
    /// see [`Stage::colour_args`] / [`Stage::alpha_args`].
    pub args: u32,
    /// The colour stage code.
    pub colour_op: u32,
    /// The alpha stage code.
    pub alpha_op: u32,
    /// The layer's runtime texFlags plus the builder's `0x400000` / `0x80000`
    /// accumulators. Carries sampler state.
    pub tex_flags: u32,
    /// Which of the material's textures this stage samples, as an index into
    /// the material's own layer run (layered: the layer; binary: the `GRSN`
    /// texture map entry, an index into the model material's layers). `None`
    /// for a textureless stage.
    pub texture: Option<u32>,
    /// The stage's texcoord.
    pub tex_coord: StageTexCoord,
    /// The stage's transform.
    pub transform: StageTransform,
}

/// A stage argument source, `D3DTA_*`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StageArg {
    /// This stage's texture.
    Texture,
    /// The previous stage's result (the vertex diffuse at stage 0).
    Current,
    /// The vertex diffuse colour (`1.0` when the vertex format has none).
    Diffuse,
    /// The texture factor: the sub-model colour.
    TFactor,
}

/// One argument and whether it is complemented (`1 - x`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct StageArgRef {
    /// The source.
    pub source: StageArg,
    /// `D3DTA_COMPLEMENT`.
    pub complement: bool,
}

impl Stage {
    /// The colour pair the D3D9 translator decodes from
    /// [`Stage::args`], **before** [`TexOpRow::swap_args`] is applied.
    #[must_use]
    pub const fn colour_args(&self) -> (StageArgRef, StageArgRef) {
        let a = self.args;
        let arg1 = if a & 0x1 != 0 {
            StageArg::Texture
        } else if a & 0x10 != 0 {
            StageArg::Diffuse
        } else if a & 0x4 != 0 {
            StageArg::TFactor
        } else {
            StageArg::Current
        };
        let arg2 = if a & 0x400 != 0 {
            StageArg::Diffuse
        } else if a & 0x100 != 0 {
            StageArg::TFactor
        } else {
            StageArg::Current
        };
        (
            StageArgRef {
                source: arg1,
                complement: a & 0x40 != 0,
            },
            StageArgRef {
                source: arg2,
                complement: a & 0x1000 != 0,
            },
        )
    }

    /// The alpha pair, as [`Stage::colour_args`] from the odd bits.
    #[must_use]
    pub const fn alpha_args(&self) -> (StageArgRef, StageArgRef) {
        let a = self.args;
        let arg1 = if a & 0x2 != 0 {
            StageArg::Texture
        } else if a & 0x20 != 0 {
            StageArg::Diffuse
        } else if a & 0x8 != 0 {
            StageArg::TFactor
        } else {
            StageArg::Current
        };
        let arg2 = if a & 0x800 != 0 {
            StageArg::Diffuse
        } else if a & 0x200 != 0 {
            StageArg::TFactor
        } else {
            StageArg::Current
        };
        (
            StageArgRef {
                source: arg1,
                complement: a & 0x80 != 0,
            },
            StageArgRef {
                source: arg2,
                complement: a & 0x2000 != 0,
            },
        )
    }
}

/// One pass: its stages, the last being the final (blend) stage.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StagePass {
    /// The stages, in order.
    pub stages: Vec<Stage>,
}

impl StagePass {
    /// The pass's framebuffer blend row: the final stage's colour op.
    #[must_use]
    pub fn blend_op(&self) -> Option<u32> {
        self.stages.last().map(|stage| stage.colour_op)
    }

    /// Whether any non-final stage's COLOUR op is one the D3D9 translator
    /// refuses (a `D3DTOP_DISABLE` row, the `0x161716` mask): the client's
    /// The pass translation then fails and the pass build rebuilds the pass one stage
    /// shorter ([`build_program`]); a program still holding one could not
    /// shrink. Whether an alpha op can trap the same way is not known.
    #[must_use]
    pub fn is_trapped(&self) -> bool {
        let n = self.stages.len().saturating_sub(1);
        self.stages
            .iter()
            .take(n)
            .any(|stage| texop_row(stage.colour_op).is_none_or(|row| row.d3d_op == 1))
    }
}

/// One layer as the builder and the fixup read it: the arrays
/// The material create / the shader binary hold, in the runtime bit layout.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct StageLayer {
    /// The authored texture-stage op, `0..16` (binary: already through
    /// `GRSN_OP_TABLE`).
    pub op: u32,
    /// The runtime texFlags word.
    pub tex_flags: u32,
    /// The texcoord the fixup writes for a stage sampling this layer.
    pub tex_coord: StageTexCoord,
    /// The transform the fixup writes for it.
    pub transform: StageTransform,
    /// The texture index the fixup writes for it (layered: the layer itself;
    /// binary: the `GRSN` texture map entry).
    pub texture: u32,
}

/// Why no stage program could be built. Every `Refused` is a place the
/// client aborts.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StageError {
    /// The material has no layers.
    #[error("the material has no layers")]
    NoLayers,
    /// More than [`MAX_LAYERS`] layers.
    #[error("{count} layers, the client allows at most {MAX_LAYERS}")]
    TooManyLayers {
        /// The layer count.
        count: usize,
    },
    /// An authored op outside `0..16`
    #[error("layer {layer} op {op} is outside the authored range 0..16")]
    OpOutOfDomain {
        /// The layer.
        layer: usize,
        /// The op.
        op: u32,
    },
    /// A stage budget outside `2..=MAX_STAGE_BUDGET`.
    #[error("stage budget {budget} is outside 2..={MAX_STAGE_BUDGET}")]
    BudgetOutOfRange {
        /// The budget.
        budget: usize,
    },
    /// The data is something the client refuses.
    #[error("the client refuses this material: {reason}")]
    Refused {
        /// What it refuses.
        reason: &'static str,
    },
    /// The material needs more than [`MAX_PASSES`] passes.
    #[error("the material needs more than {MAX_PASSES} passes")]
    TooManyPasses,
    /// The builder stopped making progress (a guard; the client would loop).
    #[error("the stage builder made no progress")]
    NoProgress,
}

/// `OpX`: `true` when the stage's alpha may follow its colour
/// op, `false` when the builder forces alpha to [`OP_PASSTHROUGH`] — the
/// self-reversing ops `{0, 3, 6, 9, 10, 13, 14}`.
#[must_use]
pub fn op_x(op: u32) -> bool {
    let reverse = usize::try_from(op)
        .ok()
        .and_then(|i| GR_TEXOP_REVERSE.get(i))
        .copied();
    !matches!(reverse, Some(r) if r < 16 && op != 11 && op != 12)
}

/// The flags-derived stage op: `3` ADD, `7` for DXTL, `13` MODULATE, `14`
/// MODULATE2X, else [`OP_PLAIN`].
#[must_use]
pub const fn flag_op(flags: u32) -> u32 {
    if flags & F_OP_ADD != 0 {
        3
    } else if flags & F_DXTL != 0 {
        7
    } else if flags & F_OP_MODULATE != 0 {
        13
    } else if flags & F_OP_MODULATE2X != 0 {
        14
    } else {
        OP_PLAIN
    }
}

/// The binary dialect's texFlags remap: `GRSN +0x18`'s file
/// bits into the runtime layout, then its normalisation. File bit 17 is
/// `SHARP_CUTOUT` (`0x40000`), file bit 21 is MODULATE2X (`0x4`).
#[must_use]
#[allow(
    clippy::verbose_bit_mask,
    reason = "each mask test is one rule of the remap"
)]
pub fn binary_tex_flags(raw: u32) -> u32 {
    const MAP: [(u32, u32); 19] = [
        (0x1, 0x1),
        (0x2, 0x2),
        (0x20_0000, 0x4),
        (0x4, 0x8),
        (0x8, 0x10),
        (0x10, 0x20),
        (0x20, 0x40),
        (0x40, 0x80),
        (0x80, 0x100),
        (0x100, 0x200),
        (0x200, 0x400),
        (0x400, 0x800),
        (0x800, 0x1000),
        (0x1000, 0x2000),
        (0x2000, 0x4000),
        (0x4000, 0x8000),
        (0x1_0000, 0x2_0000),
        (0x2_0000, 0x4_0000),
        (0x10_0000, 0x20_0000),
    ];
    let mut r = 0u32;
    for &(file, runtime) in &MAP {
        if raw & file != 0 {
            r |= runtime;
        }
    }
    if (r & 0x7).count_ones() > 1 {
        r &= !0x7;
    }
    if r & 0x28 == 0x28 {
        r &= !0x28;
    }
    if r & 0x50 == 0x50 {
        r &= !0x50;
    }
    if r & 0x7 == 0 {
        r &= !0x78;
    }
    if r & 0x78 == 0 {
        r &= !0x7;
    }
    r
}

/// A pre-fixup stage: what the stage pass builder writes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct RawStage {
    colour_op: u32,
    alpha_op: u32,
    tex_flags: u32,
    layer: Option<usize>,
}

/// The group analyser's result.
#[derive(Clone, Copy, Default, Debug)]
struct Group {
    len: usize,
    /// Non-identity layers (the ones that sample a texture).
    textured: u32,
    identity: u32,
    /// Non-identity layers whose flags carry an op.
    flag_op: u32,
    /// Non-identity layers that could not join the group's repeated op.
    non_plain: u32,
    /// The group ended on a REVERSED layer.
    stopped: bool,
}

fn op_at(ops: &[u32], i: usize) -> Result<u32, StageError> {
    ops.get(i).copied().ok_or(StageError::Refused {
        reason: "no layer at that index",
    })
}

fn table<T: Copy>(t: &[T], i: u32) -> Option<T> {
    usize::try_from(i).ok().and_then(|i| t.get(i)).copied()
}

/// The group analyser, over the layers from `base`.
fn analyse(ops: &[u32], flags: &[u32]) -> Result<Group, StageError> {
    let n = ops.len();
    if n == 0 {
        return Err(StageError::Refused {
            reason: "no layer at that index",
        });
    }
    let has_load = matches!(ops.first(), Some(0..=2));
    let load = usize::from(has_load);
    // The group's reference op: the layer after the load, or the first.
    let reference = ops.get(load).copied();
    let mut group = Group::default();
    let mut seen_non_plain = false;
    let mut i = 0usize;
    loop {
        let f = flags.get(i).copied().unwrap_or(0);
        if i != 0 && f & F_REVERSED != 0 {
            group.stopped = true;
            return Ok(group);
        }
        let sop = flag_op(f);
        let non_plain = if sop == OP_PLAIN {
            false
        } else {
            let merges = load < n
                && Some(sop) == reference
                && table(&GROUP_REPEATABLE, sop).unwrap_or(false);
            if merges {
                false
            } else {
                if seen_non_plain {
                    return Ok(group);
                }
                if i != 0 && table(&GR_TEXOP_REVERSE, op_at(ops, i)?) == Some(24) {
                    return Ok(group);
                }
                seen_non_plain = true;
                true
            }
        };
        if i > load {
            let op = op_at(ops, i)?;
            if Some(op) != reference
                || !table(&GROUP_REPEATABLE, op).unwrap_or(false)
                || (!has_load && !table(&GROUP_COMMUTATIVE, op).unwrap_or(false))
            {
                return Ok(group);
            }
        }
        let bit = 1u32 << i;
        if f & F_IDENTITY == 0 {
            group.textured |= bit;
            if sop != OP_PLAIN {
                group.flag_op |= bit;
            }
            if non_plain {
                group.non_plain |= bit;
            }
        } else {
            if sop == OP_PLAIN {
                return Err(StageError::Refused {
                    reason: "an identity layer carries no op",
                });
            }
            group.identity |= bit;
        }
        group.len = group.len.saturating_add(1);
        i = group.len;
        if i >= n {
            return Ok(group);
        }
    }
}

/// The stage pass builder's per-call state.
struct Builder<'a> {
    ops: &'a [u32],
    flags: &'a [u32],
    /// Pass `k`'s stage budget.
    budgets: &'a [usize; MAX_PASSES],
    /// The pass being built
    pass: usize,
    stage: usize,
    bit19: bool,
    base: usize,
    final_op: u32,
    rev_pending: u32,
    bit22: bool,
    group: Group,
    current: Vec<RawStage>,
}

impl Builder<'_> {
    /// This pass's stage budget.
    fn budget(&self) -> usize {
        self.budgets
            .get(self.pass)
            .copied()
            .unwrap_or(MAX_STAGE_BUDGET)
    }

    fn accumulators(&self) -> u32 {
        (if self.bit22 { F_REVERSED } else { 0 }) | (if self.bit19 { F_B19 } else { 0 })
    }

    fn push(&mut self, colour_op: u32, alpha_op: u32, flags: u32, layer: Option<usize>) {
        let word = flags | self.accumulators();
        self.current.push(RawStage {
            colour_op,
            alpha_op,
            tex_flags: word,
            layer,
        });
        self.stage = self.stage.saturating_add(1);
        self.bit22 |= word & F_REVERSED != 0;
        self.bit19 |= word & F_B19 != 0;
    }

    fn flags_at(&self, c: usize) -> u32 {
        self.flags
            .get(self.base.saturating_add(c))
            .copied()
            .unwrap_or(0)
    }

    /// The first emit helper: stage 0 from a flag-op layer, possibly reversed
    /// against a load layer.
    fn emit_first(&mut self) -> Result<(), StageError> {
        let g = self.group;
        if self.stage != 0 || g.flag_op & g.textured == 0 {
            return Ok(());
        }
        let sel = if g.non_plain == 0 {
            let m = !g.non_plain & g.flag_op & g.textured;
            m.isolate_lowest_one()
        } else {
            if g.non_plain != g.non_plain & g.non_plain.wrapping_neg() {
                return Err(StageError::Refused {
                    reason: "more than one layer cannot join its group",
                });
            }
            if g.non_plain & g.textured == 0 {
                return Err(StageError::Refused {
                    reason: "the layer outside the group has no texture",
                });
            }
            g.non_plain
        };
        if sel == 0 {
            return Ok(());
        }
        let c = sel.trailing_zeros() as usize;
        let mut reversed = false;
        if sel != 1 && matches!(self.ops.get(self.base), Some(0..=2)) {
            let rev = table(
                &GR_TEXOP_REVERSE,
                op_at(self.ops, self.base.saturating_add(c))?,
            )
            .unwrap_or(24);
            if rev == 24 {
                return Err(StageError::Refused {
                    reason: "the op has no reverse",
                });
            }
            if rev >= 16 && self.budget() < 2 {
                return Ok(());
            }
            reversed = true;
            self.rev_pending = rev;
        }
        let f = self.flags_at(c);
        let colour = flag_op(f);
        let alpha = if (reversed && op_x(self.rev_pending)) || op_x(self.final_op) {
            colour
        } else {
            OP_PASSTHROUGH
        };
        self.push(colour, alpha, f, Some(self.base.saturating_add(c)));
        let keep = !sel;
        self.group.textured &= keep;
        self.group.flag_op &= keep;
        self.group.non_plain &= keep;
        Ok(())
    }

    /// One plain (or identity) layer.
    fn emit_plain(&mut self) -> Result<(), StageError> {
        let g = self.group;
        if self.stage.saturating_add(1) == self.budget() {
            return Ok(());
        }
        let m = (g.identity | g.textured) & !g.non_plain;
        if m == 0 {
            return Ok(());
        }
        let sel = m.isolate_lowest_one();
        let c = sel.trailing_zeros() as usize;
        let (colour, alpha) = if self.stage == 0 {
            (
                0,
                if op_x(self.final_op) {
                    0
                } else {
                    OP_PASSTHROUGH
                },
            )
        } else {
            let op = op_at(self.ops, self.base.saturating_add(c))?;
            let colour = match op {
                0 => self.rev_pending,
                1 | 2 => op,
                _ => {
                    if self.stage == 1 && self.rev_pending != 0 {
                        return Err(StageError::Refused {
                            reason: "a reversed op is still pending at stage 1",
                        });
                    }
                    op
                }
            };
            (colour, OP_PASSTHROUGH)
        };
        let textured = sel & g.textured != 0;
        let f = self.flags_at(c);
        self.push(
            colour,
            alpha,
            f,
            textured.then_some(self.base.saturating_add(c)),
        );
        if textured {
            self.group.textured &= !sel;
        } else {
            self.group.identity &= !sel;
        }
        Ok(())
    }

    /// The second emit helper: a textureless stage carrying a plain layer's flag op.
    fn emit_flag_op(&mut self) -> Result<(), StageError> {
        let g = self.group;
        if self.stage.saturating_add(1) == self.budget()
            || g.textured & !g.non_plain != 0
            || (self.rev_pending != 0 && self.stage == 1)
        {
            return Ok(());
        }
        let m = g.flag_op & !g.non_plain;
        if m == 0 {
            return Ok(());
        }
        let sel = m.isolate_lowest_one();
        let c = sel.trailing_zeros() as usize;
        let f = self.flags_at(c);
        let (colour, alpha) = if self.stage == 0 {
            let op = flag_op(f);
            if op == OP_PLAIN {
                return Err(StageError::Refused {
                    reason: "a textureless first stage has no op",
                });
            }
            self.final_op = op;
            (0, if op_x(op) { 0 } else { OP_PASSTHROUGH })
        } else {
            (flag_op(f), OP_PASSTHROUGH)
        };
        self.push(colour, alpha, f, None);
        self.group.identity &= !sel;
        self.group.flag_op &= !sel;
        self.group.non_plain &= !sel;
        Ok(())
    }

    fn pass_ends(&self, pending: u32) -> bool {
        let g = self.group;
        let f = self.final_op;
        let load_like = matches!(f, 0..=2);
        self.stage.saturating_add(1) == self.budget()
            || (g.non_plain != 0 && pending & !g.non_plain == 0)
            || (f != 0 && !matches!(f, 1 | 2) && !table(&GROUP_COMMUTATIVE, f).unwrap_or(false))
            || (!load_like && pending == 0)
            || (self.base.saturating_add(g.len) == self.ops.len() && pending == 0)
            || (g.stopped && pending == 0)
            || self.bit22
    }
}

/// Builds every pass of a material: the stage pass builder run once per pass
/// until it reports done, as the D3D9 shader stage's constructor does. Returns
/// the raw (pre-fixup) stages.
fn build_raw(
    ops: &[u32],
    flags: &[u32],
    budgets: &[usize; MAX_PASSES],
) -> Result<Vec<Vec<RawStage>>, StageError> {
    let mut b = Builder {
        ops,
        flags,
        budgets,
        pass: 0,
        stage: 0,
        bit19: false,
        base: 0,
        final_op: 0,
        rev_pending: 0,
        bit22: false,
        group: Group::default(),
        current: Vec::new(),
    };
    let mut passes: Vec<Vec<RawStage>> = Vec::new();
    // Each iteration either emits a stage, ends a pass or moves the base, so
    // a bound on the sum is a bound on the work; exceeding it is a builder
    // that stopped moving, which the client would spin on.
    let mut steps = 0usize;
    'group: loop {
        let rest_ops = ops.get(b.base..).unwrap_or_default();
        let rest_flags = flags.get(b.base..).unwrap_or_default();
        b.group = analyse(rest_ops, rest_flags)?;
        if b.stage == 0 {
            b.final_op = op_at(ops, b.base)?;
        }
        b.rev_pending = 0;
        loop {
            steps = steps.saturating_add(1);
            if steps > 64 * MAX_PASSES {
                return Err(StageError::NoProgress);
            }
            let g = b.group;
            if g.non_plain | g.flag_op | g.identity | g.textured == 0 {
                b.base = b.base.saturating_add(g.len);
                continue 'group;
            }
            b.emit_first()?;
            b.emit_plain()?;
            b.emit_flag_op()?;
            let pending = b.group.flag_op | b.group.textured;
            if !b.pass_ends(pending) {
                continue;
            }
            // The final stage.
            let word = b.accumulators();
            b.current.push(RawStage {
                colour_op: b.final_op,
                alpha_op: OP_PLAIN,
                tex_flags: word,
                layer: None,
            });
            b.bit19 |= word & F_B19 != 0;
            b.group.identity &= !1;
            if b.current.len() > b.budget() {
                return Err(StageError::Refused {
                    reason: "the pass is over its stage budget",
                });
            }
            passes.push(core::mem::take(&mut b.current));
            b.pass = passes.len();
            let end = b.base.saturating_add(b.group.len);
            let done = pending == 0 && end == ops.len();
            b.stage = 0;
            b.rev_pending = 0;
            b.bit22 = false;
            b.final_op = op_at(ops, end.saturating_sub(1))?;
            b.group.stopped = false;
            if done {
                return Ok(passes);
            }
            if passes.len() >= MAX_PASSES {
                return Err(StageError::TooManyPasses);
            }
        }
    }
}

/// The post-fixup run after the builder: the argument word, the two op
/// rewrites, and the texcoord / transform / texture of each stage.
fn fix_up(raw: &[RawStage], layers: &[StageLayer]) -> StagePass {
    let last = raw.len().saturating_sub(1);
    let stages = raw
        .iter()
        .enumerate()
        .map(|(s, r)| {
            let mut colour_op = r.colour_op;
            let mut alpha_op = r.alpha_op;
            let f = r.tex_flags;
            let mut args = 0u32;
            if s != last {
                args = match r.layer {
                    None if f & F_COLOUR_DIFFUSE != 0 => 0x10,
                    None if f & F_COLOUR_TFACTOR != 0 => 0x4,
                    None => {
                        colour_op = OP_PASSTHROUGH;
                        0
                    }
                    Some(_) if s != 0 => 0x1,
                    Some(_) if f & F_COLOUR_DIFFUSE != 0 => 0x401,
                    Some(_) if f & (F_COLOUR_TFACTOR | F_DXTL) != 0 => 0x101,
                    Some(_) => {
                        colour_op = 0;
                        0x1
                    }
                };
                if alpha_op != OP_PASSTHROUGH {
                    match r.layer {
                        None if f & F_ALPHA_DIFFUSE != 0 => args |= 0x20,
                        None if f & F_ALPHA_TFACTOR != 0 => args |= 0x8,
                        None => alpha_op = OP_PASSTHROUGH,
                        Some(_) if s != 0 => args |= 0x2,
                        Some(_) if f & F_ALPHA_DIFFUSE != 0 => args |= 0x802,
                        Some(_) if f & F_ALPHA_TFACTOR != 0 => args |= 0x202,
                        Some(_) => {
                            args |= 0x2;
                            alpha_op = 0;
                        }
                    }
                }
            }
            let layer = r.layer.and_then(|i| layers.get(i));
            Stage {
                args,
                colour_op,
                alpha_op,
                tex_flags: f,
                texture: layer.map(|l| l.texture),
                tex_coord: layer.map_or(StageTexCoord::None, |l| l.tex_coord),
                transform: layer.map_or(StageTransform::None, |l| l.transform),
            }
        })
        .collect();
    StagePass { stages }
}

/// Builds a material's stage program from its layers.
///
/// `budget` is the per-pass stage budget, `min(MaxTextureBlendStages + 1, 7)`
/// on the client's device; [`MAX_STAGE_BUDGET`] is what an eight-stage D3D9
/// device gets.
///
/// # Errors
///
/// Any [`StageError`].
pub fn build_program(layers: &[StageLayer], budget: usize) -> Result<Vec<StagePass>, StageError> {
    if layers.is_empty() {
        return Err(StageError::NoLayers);
    }
    if layers.len() > MAX_LAYERS {
        return Err(StageError::TooManyLayers {
            count: layers.len(),
        });
    }
    if !(2..=MAX_STAGE_BUDGET).contains(&budget) {
        return Err(StageError::BudgetOutOfRange { budget });
    }
    if let Some((layer, l)) = layers.iter().enumerate().find(|(_, l)| l.op >= 16) {
        return Err(StageError::OpOutOfDomain { layer, op: l.op });
    }
    let ops: Vec<u32> = layers.iter().map(|l| l.op).collect();
    let flags: Vec<u32> = layers.iter().map(|l| l.tex_flags).collect();
    // The client's pass build: pass `p` builds
    // with the device budget, every earlier pass replayed at its own accepted
    // stage count; a pass the pass translation refuses -- a
    // trapped stage -- is rebuilt with one stage fewer, so its last layers move
    // to the next pass. A pass that cannot shrink stays trapped.
    let mut budgets = [budget; MAX_PASSES];
    let mut pass = 0;
    loop {
        let raw = build_raw(&ops, &flags, &budgets)?;
        let Some(stages) = raw.get(pass) else {
            return Ok(raw.iter().map(|pass| fix_up(pass, layers)).collect());
        };
        let count = stages.len();
        let slot = budgets.get_mut(pass).ok_or(StageError::TooManyPasses)?;
        if count > MIN_STAGES && fix_up(stages, layers).is_trapped() {
            *slot = count.saturating_sub(1);
        } else {
            *slot = count;
            pass = pass.saturating_add(1);
        }
    }
}

/// The fewest stages a pass translates with: one texture stage and the final
/// blend stage (the pass translation requires at least two stages).
const MIN_STAGES: usize = 2;

/// One stage of the client's effect material create: the caller's own
/// per-stage arrays, no layer ops.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct EffectStage {
    /// The packed argument word ([`Stage::args`]).
    pub args: u32,
    /// The colour stage code
    pub colour_op: u32,
    /// The alpha stage code
    pub alpha_op: u32,
    /// The runtime texFlags word.
    pub tex_flags: u32,
    /// The texture it samples (the caller's index).
    pub texture: u32,
    /// Its texcoord.
    pub tex_coord: StageTexCoord,
    /// Its transform, read only when `tex_flags & 0x800`.
    pub transform: StageTransform,
}

/// `GR_TEXOPS`: a stage code must be below it.
const GR_TEXOPS: u32 = 0x18;
/// The stage code that sets texFlags `0x800000` on its stage (`0x17`).
const OP_SETS_800000: u32 = 0x17;
/// texFlags `0x800`: the stage reads its transform.
const F_TRANSFORM: u32 = 0x800;
/// texFlags a stage with a generated texcoord gets.
const F_GENERATED: u32 = 0x100_0000;
/// texFlags a stage with a mesh texcoord loses.
const F_NOT_UV: u32 = 0x1000;
/// texFlags a `0x17` stage gets.
const F_OP_17: u32 = 0x80_0000;
/// The texFlags the final stage accumulates from its pass's stages.
const F_FINAL_ACC: u32 = 0x48_0000;
/// The pass ops `0x11..=0x16` remap through this table.
const EFFECT_PASS_OP_REMAP: [u32; 6] = [1, 2, 4, 5, 7, 8];
/// The first pass op the remap covers.
const EFFECT_PASS_OP_REMAP_FROM: u32 = 0x11;

/// The effect shader's stage program (its pass build
/// copies what the constructor built).
/// Pass `p` is its `stages_per_pass[p]` stages from `stages`, in order, each
/// as given but its texFlags: a generated texcoord ORs `0x1000000`, a mesh one
/// clears `0x1000`; a `0x17` colour or alpha code ORs `0x800000`; the
/// transform is kept only under texFlags `0x800`. Then the final stage: colour
/// code `pass_ops[p]` (`0x11..=0x16` through `{1, 2, 4, 5, 7, 8}`), alpha
/// code `0x18`, texFlags the OR of the pass's stages' `0x480000`, no texture.
/// No grouping, no layer ops: the caller's arrays are the program.
///
/// # Errors
///
/// [`StageError::NoLayers`] for no pass or an empty pass; a code at or past
/// `GR_TEXOPS` is [`StageError::OpOutOfDomain`] (the client refuses them);
/// [`StageError::TooManyPasses`] past
/// [`MAX_PASSES`]; too few `stages` for the counts is
/// [`StageError::NoLayers`].
pub fn effect_program(
    pass_ops: &[u32],
    stages_per_pass: &[usize],
    stages: &[EffectStage],
) -> Result<Vec<StagePass>, StageError> {
    if pass_ops.is_empty() || pass_ops.len() != stages_per_pass.len() {
        return Err(StageError::NoLayers);
    }
    if pass_ops.len() > MAX_PASSES {
        return Err(StageError::TooManyPasses);
    }
    let mut rest = stages;
    let mut out = Vec::with_capacity(pass_ops.len());
    for (&pass_op, &count) in pass_ops.iter().zip(stages_per_pass) {
        if count == 0 || count > rest.len() {
            return Err(StageError::NoLayers);
        }
        let (here, after) = rest.split_at(count);
        rest = after;
        let mut acc = 0_u32;
        let mut pass = Vec::with_capacity(count.saturating_add(1));
        for (layer, stage) in here.iter().enumerate() {
            for op in [stage.colour_op, stage.alpha_op] {
                if op >= GR_TEXOPS {
                    return Err(StageError::OpOutOfDomain { layer, op });
                }
            }
            let mut flags = match stage.tex_coord {
                StageTexCoord::Generated(_) => stage.tex_flags | F_GENERATED,
                StageTexCoord::Uv(_) | StageTexCoord::None => stage.tex_flags & !F_NOT_UV,
            };
            if stage.colour_op == OP_SETS_800000 || stage.alpha_op == OP_SETS_800000 {
                flags |= F_OP_17;
            }
            acc |= flags & F_FINAL_ACC;
            pass.push(Stage {
                args: stage.args,
                colour_op: stage.colour_op,
                alpha_op: stage.alpha_op,
                tex_flags: flags,
                texture: Some(stage.texture),
                tex_coord: stage.tex_coord,
                transform: if stage.tex_flags & F_TRANSFORM == 0 {
                    StageTransform::None
                } else {
                    stage.transform
                },
            });
        }
        let blend = pass_op
            .checked_sub(EFFECT_PASS_OP_REMAP_FROM)
            .and_then(|i| usize::try_from(i).ok())
            .and_then(|i| EFFECT_PASS_OP_REMAP.get(i).copied())
            .unwrap_or(pass_op);
        pass.push(Stage {
            args: FINAL_ARGS,
            colour_op: blend,
            alpha_op: OP_PLAIN,
            tex_flags: acc,
            texture: None,
            tex_coord: StageTexCoord::None,
            transform: StageTransform::None,
        });
        out.push(StagePass { stages: pass });
    }
    Ok(out)
}

/// The final stage's argument word (`0x7FFF_FFFF`, the ctor's).
const FINAL_ARGS: u32 = 0x7FFF_FFFF;

/// The mod2x rewrite of the layered material-create wrapper:
/// while the map's mod2x latch
/// is set, every layer with `(texFlags & 0x22) == 0x22`
/// (MODULATE + colour DIFFUSE) becomes `texFlags & !0x2 | 0x4` (MODULATE2X),
/// and the material ORs `0x2000` (TFACTOR halved) into its flags. Returns
/// whether any layer was rewritten, i.e. whether `0x2000` is set.
/// The binary shader path does not go through this wrapper: layered only.
pub fn promote_mod2x(layers: &mut [StageLayer]) -> bool {
    let mut any = false;
    for layer in layers {
        if layer.tex_flags & 0x22 == 0x22 {
            layer.tex_flags = layer.tex_flags & !F_OP_MODULATE | F_OP_MODULATE2X;
            any = true;
        }
    }
    any
}

/// A layered material's layers as the builder reads them: ops = disk array 4 through the 13-entry
/// table, texFlags = array 1, texcoords = array 2, and the transform array as the parser leaves
/// it, zero (the caller then resolves each `TRANSFORM` layer's channel id, as the instance
/// model's build does; [`StageTransform::Value`]): a layer without [`TexFlags::TRANSFORM`] gets
/// `0xFFFF_FFFF`, no matrix, so only its `TRANSFORM` layers scroll.
///
/// **A generated layer without `TRANSFORM` gets it at instance build**: the
/// client gives every generated layer without `0x800` that flag and the
/// transform slot `channels + (geometry flags >> 2 & 1)` (the parser flags the
/// model `0x8` for exactly these), and fills that slot, under model flag `0x8`,
/// with `Translate(0.5, 0.5, 0) · Scale(0.5, −0.5, 1)`: the sphere-map remap `u
/// = 0.5 x + 0.5`, `v = −0.5 y + 0.5`. So the layer's matrix is that remap,
/// never a channel: `generated_slot` is the model's channel count, the first
/// slot past them (geometry flag `0x4`'s identity slot before it is not known;
/// either slot is past the channels).
#[must_use]
pub fn layered_layers(
    section: &LayeredMaterials,
    material: &LayeredMaterial,
    generated_slot: u32,
) -> Vec<StageLayer> {
    section
        .layers_of(material)
        .iter()
        .enumerate()
        .map(|(i, layer)| {
            let built =
                layer.tex_coord.is_generated() && !layer.tex_flags.contains(TexFlags::TRANSFORM);
            let tex_flags = if built {
                layer.tex_flags.bits() | TexFlags::TRANSFORM
            } else {
                layer.tex_flags.bits()
            };
            (i, layer, built, tex_flags)
        })
        .map(|(i, layer, built, tex_flags)| StageLayer {
            op: layer.raw_op.get(),
            tex_flags,
            tex_coord: match layer.tex_coord {
                TexCoordSource::UvSet(set) => StageTexCoord::Uv(u32::from(set)),
                TexCoordSource::Generated1 => StageTexCoord::Generated(-1),
                TexCoordSource::Generated2 => StageTexCoord::Generated(-2),
                TexCoordSource::Generated3 => StageTexCoord::Generated(-3),
            },
            transform: if built {
                StageTransform::Value(generated_slot)
            } else if layer.tex_flags.contains(TexFlags::TRANSFORM) {
                StageTransform::Value(0)
            } else {
                StageTransform::None
            },
            texture: u32::try_from(i).unwrap_or(u32::MAX),
        })
        .collect()
}

/// Why an `.amat` file's `GRSN` arrays could not be read.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum GrsnError {
    /// A read ran past the end of the input.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// Not an `'AMAT'` version 4 file.
    #[error("not an AMAT v4 file")]
    NotAmat,
    /// No `GRSN` chunk (a `DX9S`-only file).
    #[error("the file has no GRSN chunk")]
    NoGrsn,
    /// A chunk or a self-relative array lies outside its bounds.
    #[error("a GRSN array lies outside its chunk")]
    OutOfBounds,
}

/// A binary material's layers from its `.amat` file's `GRSN` chunk, as
/// the binary material's pass build feeds them to the builder and the fixup:
/// ops through `GRSN_OP_TABLE`, flags through [`binary_tex_flags`],
/// texcoords clamped (`-1..=-3` kept, other negatives `-2`), the texture map
/// (`+0x1C`) as the stage's texture, and the transform index (`+0x14`).
///
/// # Errors
///
/// Any [`GrsnError`].
pub fn binary_layers(amat: &[u8]) -> Result<Vec<StageLayer>, GrsnError> {
    let chunk = grsn_chunk(amat)?;
    let count = usize::try_from(chunk.at(0x08)?.u32_le()?).map_err(|_| GrsnError::OutOfBounds)?;
    let array = |field: usize| -> Result<Vec<u32>, GrsnError> {
        let rel =
            usize::try_from(chunk.at(field)?.u32_le()?).map_err(|_| GrsnError::OutOfBounds)?;
        let at = field.checked_add(rel).ok_or(GrsnError::OutOfBounds)?;
        let len = count.checked_mul(4).ok_or(GrsnError::OutOfBounds)?;
        let mut cur = chunk.window(at, len).map_err(|_| GrsnError::OutOfBounds)?;
        (0..count).map(|_| Ok(cur.u32_le()?)).collect()
    };
    let ops = array(0x0C)?;
    let tex_coords = array(0x10)?;
    let transforms = array(0x14)?;
    let flags = array(0x18)?;
    let textures = array(0x1C)?;
    Ok((0..count)
        .map(|i| {
            let get = |v: &[u32]| v.get(i).copied().unwrap_or(0);
            #[expect(
                clippy::cast_possible_wrap,
                reason = "the client reads this field as a signed int"
            )]
            let coord = get(&tex_coords) as i32;
            let transform = get(&transforms);
            StageLayer {
                op: remap_op(get(&ops)),
                tex_flags: binary_tex_flags(get(&flags)),
                tex_coord: match coord {
                    -3 => StageTexCoord::Generated(-3),
                    -1 => StageTexCoord::Generated(-1),
                    c if c < 0 => StageTexCoord::Generated(-2),
                    c => StageTexCoord::Uv(c.unsigned_abs()),
                },
                transform: if transform == u32::MAX {
                    StageTransform::None
                } else {
                    StageTransform::TableIndex(transform)
                },
                texture: get(&textures),
            }
        })
        .collect())
}

/// The `GRSN` chunk of an `.amat` file, tag included, as its own window.
fn grsn_chunk(amat: &[u8]) -> Result<Cursor<'_>, GrsnError> {
    let mut cur = Cursor::new(amat);
    if cur.array::<4>()? != AMAT_MAGIC || cur.u32_le()? != AMAT_VERSION {
        return Err(GrsnError::NotAmat);
    }
    while !cur.is_empty() {
        let start = cur.position();
        let tag = cur.array::<4>()?;
        let len = usize::try_from(cur.u32_le()?).map_err(|_| GrsnError::OutOfBounds)?;
        let whole = len.checked_add(8).ok_or(GrsnError::OutOfBounds)?;
        let chunk = cur
            .window(start, whole)
            .map_err(|_| GrsnError::OutOfBounds)?;
        cur.skip(len).map_err(|_| GrsnError::OutOfBounds)?;
        if tag == GRSN_TAG {
            return Ok(chunk);
        }
    }
    Err(GrsnError::NoGrsn)
}

#[cfg(test)]
mod tests;
