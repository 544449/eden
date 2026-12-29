//! The Direct3D 9 vocabulary `eden-assets` and `eden-render` both name:
//! a pixel program's instruction ops ([`PsOp`]) and the blend factors
//! ([`BlendFactor`]).
//!
//! They live here so neither crate names the other's types: `eden-assets`
//! re-exports them as `material::dx9s::ps::Op` and `material::BlendFactor`,
//! `eden-render` as `dx9s::Op` and `BlendFactor`. Plain data: no decoding,
//! no pipeline state (crate layer L1).
//!
//! # Sources
//!
//! Names and values are Direct3D 9's documented ones (`D3DSIO_*`,
//! `D3DBLEND_*`); the semantics notes are `eden-assets`' `material::dx9s::ps`
//! decoder's.

/// A pixel program instruction, by what it computes (Direct3D 9 names).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PsOp {
    /// `mov`.
    Mov,
    /// `add`.
    Add,
    /// `sub`.
    Sub,
    /// `mad a, b, c`: `a * b + c`.
    Mad,
    /// `mul`.
    Mul,
    /// `rcp` (scalar).
    Rcp,
    /// `rsq` (scalar).
    Rsq,
    /// `dp3` (scalar, replicated).
    Dp3,
    /// `dp4` (scalar, replicated).
    Dp4,
    /// `min`.
    Min,
    /// `max`.
    Max,
    /// `slt`: `a < b ? 1 : 0`.
    Slt,
    /// `sge`: `a >= b ? 1 : 0`.
    Sge,
    /// `exp` (`2^x`).
    Exp,
    /// `log` (`log2`).
    Log,
    /// `lrp a, b, c`: `lerp(c, b, a)`.
    Lrp,
    /// `frc`.
    Frc,
    /// `pow |a|, b` (scalar).
    Pow,
    /// `nrm` (three components).
    Nrm,
    /// `cmp a, b, c`: per component `a >= 0 ? b : c`.
    Cmp,
    /// `cnd a, b, c`: per component `a > 0.5 ? b : c` (`ps_1_1`..`ps_1_3`
    /// require `a` = `r0.a`, which the swizzle replicates).
    Cnd,
    /// `texcoord` (`ps_1_1`, no source) / `texcrd` (`ps_1_4`, one source).
    TexCoord,
    /// `texkill`: discard where any of `.xyz` < 0.
    TexKill,
    /// `tex t#` (no source), `texld r#, src` (`ps_1_4`) or
    /// `texld dst, coord, s#` (`ps_2_0`).
    TexLd,
}

/// A blend factor: the eight `D3DBLEND` values the game's 24-row blend table
/// (`eden-assets` `material::blend`) can name, as a
/// closed set rather than integers.
///
/// Renderer-neutral: how an authored byte decodes into meaning. The pipeline
/// state it becomes (`ColorBlendAttachmentState`) stays in `eden-render`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum BlendFactor {
    /// `D3DBLEND_ZERO` = 1.
    Zero,
    /// `D3DBLEND_ONE` = 2.
    One,
    /// `D3DBLEND_SRCCOLOR` = 3.
    SrcColour,
    /// `D3DBLEND_INVSRCCOLOR` = 4.
    InvSrcColour,
    /// `D3DBLEND_SRCALPHA` = 5.
    SrcAlpha,
    /// `D3DBLEND_INVSRCALPHA` = 6.
    InvSrcAlpha,
    /// `D3DBLEND_DESTCOLOR` = 9.
    DestColour,
    /// `D3DBLEND_INVDESTCOLOR` = 10.
    InvDestColour,
}

impl BlendFactor {
    /// The `D3DBLEND` integer this decodes from.
    ///
    /// Kept so the blend table can be compared with the game's values directly.
    #[must_use]
    pub const fn d3d_value(self) -> u32 {
        match self {
            Self::Zero => 1,
            Self::One => 2,
            Self::SrcColour => 3,
            Self::InvSrcColour => 4,
            Self::SrcAlpha => 5,
            Self::InvSrcAlpha => 6,
            Self::DestColour => 9,
            Self::InvDestColour => 10,
        }
    }

    /// One `D3DBLEND` integer, or `None` outside the eight the table names.
    #[must_use]
    pub const fn from_d3d(d3d: u32) -> Option<Self> {
        Some(match d3d {
            1 => Self::Zero,
            2 => Self::One,
            3 => Self::SrcColour,
            4 => Self::InvSrcColour,
            5 => Self::SrcAlpha,
            6 => Self::InvSrcAlpha,
            9 => Self::DestColour,
            10 => Self::InvDestColour,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::BlendFactor;

    /// `from_d3d` inverts `d3d_value` on all eight, and refuses 7, 8 and 11
    /// (`D3DBLEND_DESTALPHA` / `INVDESTALPHA` / `SRCALPHASAT`, which the
    /// table never names). Fails when two arms of either are swapped.
    #[test]
    fn a_blend_factor_round_trips_its_d3d_value() {
        use BlendFactor::{
            DestColour, InvDestColour, InvSrcAlpha, InvSrcColour, One, SrcAlpha, SrcColour, Zero,
        };
        for factor in [
            Zero,
            One,
            SrcColour,
            InvSrcColour,
            SrcAlpha,
            InvSrcAlpha,
            DestColour,
            InvDestColour,
        ] {
            assert_eq!(BlendFactor::from_d3d(factor.d3d_value()), Some(factor));
        }
        for refused in [0, 7, 8, 11] {
            assert_eq!(BlendFactor::from_d3d(refused), None);
        }
    }
}
