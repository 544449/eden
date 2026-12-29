//! A translated pass's output alpha as the sun-shadow caster tests it
//! (the sun shadow, OURS): the program's `r0.a` / `oC0.a` resolved, at
//! load, to `clamp(scale * x + bias, low, high)` over ONE texel channel `x`,
//! so the caster cuts with the alpha the colour pass's test and blend read
//! rather than with the stage path's layer 0.
//!
//! The walk follows `emit`'s arithmetic for the alpha lane: the source
//! swizzle and modifier, the destination shift, then saturate (by
//! [`Dialect`]), co-issued groups reading before they write under
//! [`Dialect::D3d9`]. A lane is a constant, an affine-and-clamped function of
//! one texel channel, or unknown; anything the walk cannot state (a vertex
//! colour, two texels, `dp3`, a dependent read, `texkill`) is a refusal,
//! never a guess. Constants are the pass's `def`s over its filled block.
//!
//! The texel's coordinate must be a plain mesh UV set (its stage key names
//! the set and nothing else): the caster has no generated or transformed
//! coordinate.
//!
//! The rule: a DX9S pass casts by its colour-writing pass, its alpha
//! `k * sampler.w` through the sampler's slot and the stage's mesh UV set;
//! the walk is Eden's over its own translator.

use super::draw::Constants;
use super::vertex::{KEY_KIND, MESH_UV_INPUTS};
use super::{Dialect, File, Instruction, Modifier, Op, Options, Program, Reg, Source, TexForm};

/// The alpha lane.
const W: usize = 3;
/// `ps_1_x`'s colour register, `r0`.
const COLOUR_TEMP: u16 = 0;
/// `_bx2`'s and `_x2`'s factor; the shift's base.
const TWO: f32 = 2.0;
/// The bias modifiers' half.
const HALF: f32 = 0.5;

/// [`TexelSource::channel`] for `.a`: the one the caster shaders sample.
pub const ALPHA_CHANNEL: u8 = 3;

/// One texel channel the output alpha reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TexelSource {
    /// The sampler, `s#`.
    pub sampler: u16,
    /// The mesh UV set its coordinate is (the stage key).
    pub uv_set: u32,
    /// The channel, `0..=3` (`3` = `.a`), after the sampler's ramp.
    pub channel: u8,
}

/// The output alpha: `clamp(scale * x + bias, low, high)` of `source`'s
/// texel channel `x`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TexelAlpha {
    /// The channel.
    pub source: TexelSource,
    /// `k`.
    pub scale: f32,
    /// `b`.
    pub bias: f32,
    /// The clamp's floor (`-inf` without one).
    pub low: f32,
    /// The clamp's ceiling (`+inf` without one).
    pub high: f32,
}

/// The program's output alpha, resolved.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OutputAlpha {
    /// The same value everywhere.
    Constant(f32),
    /// A function of one texel channel.
    Texel(TexelAlpha),
}

/// Why the output alpha does not resolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum AlphaRefusal {
    /// It depends on something other than one texel channel and constants.
    #[error("the output alpha is not a function of one texel")]
    Unresolved,
    /// A `texkill` cuts the pass by its coordinate.
    #[error("texkill")]
    TexKill,
    /// The texel's coordinate is generated, transformed or projected.
    #[error("the texel's coordinate is not a plain mesh UV set")]
    Coordinate,
}

/// What a texel lane, or any lane, holds.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Lane {
    Const(f32),
    Texel(TexelAlpha),
    /// A texel (or a function of texels) whose coordinate the caster cannot
    /// have: [`AlphaRefusal::Coordinate`] if it reaches the output.
    Uncoordinated,
    Unknown,
}

impl Lane {
    /// Neither side states a value: an unknown one wins over a texel the
    /// caster could not sample anyway.
    fn neither(self, other: Self) -> Self {
        if self == Self::Unknown || other == Self::Unknown {
            Self::Unknown
        } else if self == Self::Uncoordinated || other == Self::Uncoordinated {
            Self::Uncoordinated
        } else {
            Self::Unknown
        }
    }

    fn scaled(self, c: f32) -> Self {
        match self {
            Self::Const(v) => Self::Const(v * c),
            Self::Texel(t) if c > 0.0 => Self::Texel(TexelAlpha {
                scale: t.scale * c,
                bias: t.bias * c,
                low: t.low * c,
                high: t.high * c,
                ..t
            }),
            Self::Texel(t) if c < 0.0 => Self::Texel(TexelAlpha {
                scale: t.scale * c,
                bias: t.bias * c,
                low: t.high * c,
                high: t.low * c,
                ..t
            }),
            Self::Texel(_) => Self::Const(0.0),
            Self::Uncoordinated | Self::Unknown => self,
        }
    }

    fn offset(self, c: f32) -> Self {
        match self {
            Self::Const(v) => Self::Const(v + c),
            Self::Texel(t) => Self::Texel(TexelAlpha {
                bias: t.bias + c,
                low: t.low + c,
                high: t.high + c,
                ..t
            }),
            Self::Uncoordinated | Self::Unknown => self,
        }
    }

    fn plus(self, other: Self) -> Self {
        match (self, other) {
            (Self::Const(a), b) | (b, Self::Const(a)) => b.offset(a),
            (Self::Texel(a), Self::Texel(b))
                if a.source == b.source && unclamped(&a) && unclamped(&b) =>
            {
                Self::Texel(TexelAlpha {
                    scale: a.scale + b.scale,
                    bias: a.bias + b.bias,
                    ..a
                })
            }
            (a, b) => a.neither(b),
        }
    }

    fn times(self, other: Self) -> Self {
        match (self, other) {
            (Self::Const(a), b) | (b, Self::Const(a)) => b.scaled(a),
            (a, b) => a.neither(b),
        }
    }

    /// `clamp(self, 0, 1)`.
    fn saturated(self) -> Self {
        match self {
            Self::Const(v) => Self::Const(v.clamp(0.0, 1.0)),
            Self::Texel(t) if t.high <= 0.0 => Self::Const(0.0),
            Self::Texel(t) if t.low >= 1.0 => Self::Const(1.0),
            Self::Texel(t) => Self::Texel(TexelAlpha {
                low: t.low.max(0.0),
                high: t.high.min(1.0),
                ..t
            }),
            Self::Uncoordinated | Self::Unknown => self,
        }
    }
}

/// No clamp applied yet: both bounds are the infinities.
fn unclamped(t: &TexelAlpha) -> bool {
    t.low.is_infinite() && t.high.is_infinite() && t.low < t.high
}

/// A register's four lanes.
type Lanes = [Lane; 4];

/// The walk's register state.
struct Walk<'a> {
    program: &'a Program,
    options: &'a Options,
    stage_keys: &'a [u32],
    constants: &'a Constants,
    temps: Vec<(u16, Lanes)>,
    textures: Vec<(u16, Lanes)>,
    colour_out: Option<Lanes>,
}

/// The output alpha of `program` translated under `options`, its pass's
/// `stage_keys` and filled `constants` block.
///
/// # Errors
///
/// [`AlphaRefusal`] when the alpha is not one texel channel's (or a
/// constant).
pub fn output_alpha(
    program: &Program,
    options: &Options,
    stage_keys: &[u32],
    constants: &Constants,
) -> Result<OutputAlpha, AlphaRefusal> {
    let mut walk = Walk {
        program,
        options,
        stage_keys,
        constants,
        temps: Vec::new(),
        textures: Vec::new(),
        colour_out: None,
    };
    let together = options.dialect == Dialect::D3d9;
    let mut pending: Vec<(&Instruction, Lanes)> = Vec::new();
    for ins in &program.instructions {
        if !ins.co_issue || !together {
            walk.flush(&mut pending);
        }
        if ins.op == Op::TexKill {
            return Err(AlphaRefusal::TexKill);
        }
        let value = walk.value(ins);
        if together {
            pending.push((ins, value));
        } else {
            walk.write(ins, value);
        }
    }
    walk.flush(&mut pending);
    let out = if program.version.sm2() {
        walk.colour_out.map_or(Lane::Unknown, |lanes| lanes[W])
    } else {
        walk.read(Reg {
            file: File::Temp,
            index: COLOUR_TEMP,
        })[W]
    };
    match out {
        Lane::Const(v) => Ok(OutputAlpha::Constant(v)),
        Lane::Texel(t) => Ok(OutputAlpha::Texel(t)),
        Lane::Uncoordinated => Err(AlphaRefusal::Coordinate),
        Lane::Unknown => Err(AlphaRefusal::Unresolved),
    }
}

impl Walk<'_> {
    fn flush(&mut self, pending: &mut Vec<(&Instruction, Lanes)>) {
        for (ins, value) in pending.drain(..) {
            self.write(ins, value);
        }
    }

    fn read(&self, reg: Reg) -> Lanes {
        let find = |list: &[(u16, Lanes)]| {
            list.iter()
                .find(|(at, _)| *at == reg.index)
                .map(|(_, lanes)| *lanes)
        };
        match reg.file {
            File::Temp => find(&self.temps).unwrap_or([Lane::Unknown; 4]),
            File::Texture if !self.program.version.sm2() => {
                find(&self.textures).unwrap_or([Lane::Unknown; 4])
            }
            File::Const => self.constant(reg.index).map(Lane::Const),
            File::ColorOut => self.colour_out.unwrap_or([Lane::Unknown; 4]),
            File::Texture | File::Input | File::Sampler => [Lane::Unknown; 4],
        }
    }

    /// `c#`: its `def`, else the filled block's.
    fn constant(&self, index: u16) -> [f32; 4] {
        self.program
            .defs
            .iter()
            .find(|(at, _)| *at == index)
            .map(|(_, bits)| bits.map(f32::from_bits))
            .or_else(|| self.constants.get(usize::from(index)).copied())
            .unwrap_or([0.0; 4])
    }

    fn source(&self, source: &Source) -> Lanes {
        let lanes = self.read(source.reg);
        source.swizzle.map(|lane| {
            let value = lanes
                .get(usize::from(lane))
                .copied()
                .unwrap_or(Lane::Unknown);
            modified(value, source.modifier)
        })
    }

    fn value(&self, ins: &Instruction) -> Lanes {
        let src: Vec<Lanes> = ins.src.iter().map(|s| self.source(s)).collect();
        let lane = |k: usize| -> Vec<Lane> {
            src.iter()
                .map(|l| l.get(k).copied().unwrap_or(Lane::Unknown))
                .collect()
        };
        match ins.op {
            Op::TexLd => self.texel(ins),
            Op::Mov | Op::Add | Op::Sub | Op::Mul | Op::Mad => {
                std::array::from_fn(|k| match (ins.op, lane(k).as_slice()) {
                    (Op::Mov, &[a]) => a,
                    (Op::Add, &[a, b]) => a.plus(b),
                    (Op::Sub, &[a, b]) => a.plus(b.scaled(-1.0)),
                    (Op::Mul, &[a, b]) => a.times(b),
                    (Op::Mad, &[a, b, c]) => a.times(b).plus(c),
                    _ => Lane::Unknown,
                })
            }
            _ => [Lane::Unknown; 4],
        }
    }

    /// `tex t#` / `texld r#, t#` / `texld d, t#, s#`: the texel, its
    /// coordinate a plain mesh UV set, else unknown.
    fn texel(&self, ins: &Instruction) -> Lanes {
        let version = self.program.version;
        let plain = |s: &Source| {
            s.reg.file == File::Texture && s.modifier == Modifier::None && s.swizzle == [0, 1, 2, 3]
        };
        let (sampler, texcoord) = if version.sm2() {
            match ins.src.as_slice() {
                [coord, sampler]
                    if sampler.reg.file == File::Sampler
                        && plain(coord)
                        && ins.tex == TexForm::Plain =>
                {
                    (sampler.reg.index, coord.reg.index)
                }
                _ => return [Lane::Unknown; 4],
            }
        } else if version.ps_1_4_or_later() {
            match ins.src.as_slice() {
                [coord] if plain(coord) => (ins.dst.reg.index, coord.reg.index),
                _ => return [Lane::Unknown; 4],
            }
        } else {
            (ins.dst.reg.index, ins.dst.reg.index)
        };
        let projected = !version.ps_1_4_or_later()
            && self
                .options
                .projected
                .checked_shr(u32::from(texcoord))
                .is_some_and(|bits| bits & 1 != 0);
        let Some(uv_set) = self.uv_set(texcoord).filter(|_| !projected) else {
            return [Lane::Uncoordinated; 4];
        };
        let plate = self
            .options
            .plates
            .checked_shr(u32::from(sampler))
            .is_some_and(|bits| bits & 1 != 0);
        if plate {
            return [Lane::Unknown; 4];
        }
        [0_u8, 1, 2, 3].map(|channel| {
            Lane::Texel(TexelAlpha {
                source: TexelSource {
                    sampler,
                    uv_set,
                    channel,
                },
                scale: 1.0,
                bias: 0.0,
                low: f32::NEG_INFINITY,
                high: f32::INFINITY,
            })
        })
    }

    /// Stage `t`'s mesh UV set, when its key is one and nothing else, and no
    /// earlier stage writes a colour output (which takes no texcoord slot).
    fn uv_set(&self, t: u16) -> Option<u32> {
        let keys = self.stage_keys.get(..=usize::from(t))?;
        let (&key, before) = keys.split_last()?;
        let shifted = before
            .iter()
            .any(|&k| k != super::vertex::KEY_NONE && k & super::vertex::KEY_COLOUR_OUT != 0);
        (!shifted && key & !KEY_KIND == 0 && key < MESH_UV_INPUTS).then_some(key)
    }

    fn write(&mut self, ins: &Instruction, value: Lanes) {
        let d3d9 = self.options.dialect == Dialect::D3d9;
        let dst = ins.dst;
        let scale = TWO.powi(i32::from(dst.shift));
        let value = value.map(|lane| {
            let lane = if dst.shift == 0 {
                lane
            } else {
                lane.scaled(scale)
            };
            if dst.saturate && (d3d9 || dst.shift == 0) {
                lane.saturated()
            } else {
                lane
            }
        });
        let mut lanes = self.read(dst.reg);
        for (k, (slot, new)) in lanes.iter_mut().zip(value).enumerate() {
            if dst.mask >> k & 1 != 0 {
                *slot = new;
            }
        }
        let list = match dst.reg.file {
            File::Temp => &mut self.temps,
            File::Texture => &mut self.textures,
            File::ColorOut if dst.reg.index == 0 => {
                self.colour_out = Some(lanes);
                return;
            }
            _ => return,
        };
        match list.iter_mut().find(|(at, _)| *at == dst.reg.index) {
            Some((_, held)) => *held = lanes,
            None => list.push((dst.reg.index, lanes)),
        }
    }
}

/// `modifier` on one lane, `emit::modify`'s forms.
fn modified(lane: Lane, modifier: Modifier) -> Lane {
    match modifier {
        Modifier::None => lane,
        Modifier::Negate => lane.scaled(-1.0),
        Modifier::Bias => lane.offset(-HALF),
        Modifier::BiasNegate => lane.offset(-HALF).scaled(-1.0),
        Modifier::Sign => lane.offset(-HALF).scaled(TWO),
        Modifier::SignNegate => lane.offset(-HALF).scaled(-TWO),
        Modifier::Complement => lane.scaled(-1.0).offset(1.0),
        Modifier::X2 => lane.scaled(TWO),
        Modifier::X2Negate => lane.scaled(-TWO),
        Modifier::Abs | Modifier::AbsNegate | Modifier::DivideZ | Modifier::DivideW => match lane {
            Lane::Const(v) if modifier == Modifier::Abs => Lane::Const(v.abs()),
            Lane::Const(v) if modifier == Modifier::AbsNegate => Lane::Const(-v.abs()),
            _ => Lane::Unknown,
        },
    }
}

/// What a caster keeps of a part whose output alpha is `alpha` under the
/// pass's alpha test, stated on the texel channel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Keep {
    /// Every fragment passes.
    All,
    /// None does.
    Nothing,
    /// The channel against a reference: `greater_equal` keeps `x >= reference`,
    /// else `x <= reference`.
    Cut {
        /// The comparison.
        greater_equal: bool,
        /// The reference on the channel.
        reference: f32,
    },
}

/// The test `test` (`None` = none) on `alpha`, restated on its channel.
#[must_use]
pub fn keep(alpha: &OutputAlpha, test: Option<crate::mesh::AlphaTest>) -> Keep {
    let Some(test) = test else {
        return Keep::All;
    };
    let passes = |v: f32| {
        if test.greater_equal {
            v >= test.reference
        } else {
            v <= test.reference
        }
    };
    let t = match alpha {
        OutputAlpha::Constant(v) => return if passes(*v) { Keep::All } else { Keep::Nothing },
        OutputAlpha::Texel(t) => t,
    };
    // `f` is monotone between its clamps: the test holds on a whole side of
    // one channel value, or everywhere, or nowhere.
    match (passes(t.low), passes(t.high)) {
        (true, true) => return Keep::All,
        (false, false) => return Keep::Nothing,
        _ => {}
    }
    let (increasing, decreasing) = (t.scale > 0.0, t.scale < 0.0);
    if !increasing && !decreasing {
        return if passes(t.bias.max(t.low).min(t.high)) {
            Keep::All
        } else {
            Keep::Nothing
        };
    }
    Keep::Cut {
        // An increasing `f` keeps the channel's side the test keeps.
        greater_equal: increasing == test.greater_equal,
        reference: (test.reference - t.bias) / t.scale,
    }
}

/// `alpha`'s scale, when the transmittance caster's `clamp(clamp(x) * k)`
/// is it over `x` in `0..=1`: no bias, a positive scale, and clamps that
/// only bound it to `0..=1`.
#[must_use]
pub fn transmit_scale(alpha: &TexelAlpha) -> Option<f32> {
    let exact = alpha.bias.abs() <= f32::EPSILON
        && alpha.scale > 0.0
        && alpha.low <= 0.0
        && alpha.high >= alpha.scale.min(1.0);
    exact.then_some(alpha.scale)
}

#[cfg(test)]
mod tests;
