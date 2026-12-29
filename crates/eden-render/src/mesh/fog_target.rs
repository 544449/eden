//! **The colour a blended pass fogs toward**, chosen per blend row.
//!
//! The client's fog is `lerp(FOGCOLOR, c, f)` for every row, but `FOGCOLOR` is
//! per pass: the client's fog setup reads its per-row table and sets
//! `D3DRS_FOGCOLOR` to the row's override or to the map haze. Each override is
//! its row's blend identity, so a fully fogged additive or modulate pass leaves
//! the framebuffer unchanged instead of adding haze. 24 rows. The row is the
//! pass's final op (`texOps[0]` for pass 0; assumed).
//!
//! The draw carries only its [`Blend`], not the op, so [`FogTarget::for_blend`]
//! keys on the factor pair. That is lossless: every row sharing a pair shares a
//! fog colour, which `for_blend_agrees_with_the_row_table` checks.

use super::{Blend, BlendFactor};

/// `texture_flag.w` for a draw that takes no haze: `mesh.frag` holds its fog
/// factor at 1 (a constant 1.0, which the client uses for a draw whose material
/// carries flag `0x100`). Out of the grey words' `1..=2` range.
pub(crate) const UNHAZED_WORD: f32 = 3.0;

/// The fog target of each texture-op row `0 ..= 23`: a row without an
/// override fogs to the haze; an override to `0x00000000` is
/// [`FogTarget::Black`], `0xFFFFFFFF` [`FogTarget::White`], `0xFF7F7F7F`
/// [`FogTarget::Grey`].
#[rustfmt::skip]
const FOG_ROWS: [FogTarget; 24] = {
    use FogTarget::{Black, Grey, Haze, White};
    [
        Haze,  // 0
        Haze,  // 1
        Haze,  // 2
        Black, // 3
        Black, // 4
        Black, // 5
        Black, // 6
        Haze,  // 7
        Haze,  // 8
        Black, // 9
        White, // 10
        Black, // 11
        Black, // 12
        White, // 13
        Grey,  // 14
        Black, // 15
        Haze,  // 16
        Haze,  // 17
        Haze,  // 18
        Black, // 19
        Black, // 20
        Haze,  // 21
        Haze,  // 22
        Haze,  // 23
    ]
};

/// What a pass fogs toward.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FogTarget {
    /// The map haze, `MeshPass::set_fog`'s colour.
    Haze,
    /// `0x000000`: the identity of an additive pass.
    Black,
    /// `0xFFFFFF`: the identity of a modulate pass.
    White,
    /// `0x7F7F7F`: the identity of a mod2x pass (row 14).
    Grey,
}

impl FogTarget {
    /// The fog colour of blend row `row` (`FOG_ROWS`).
    ///
    /// A row at or above `GR_TEXOPS` (24) gets [`FogTarget::Haze`]: the
    /// conservative choice, and what every draw fogged to before this table.
    #[must_use]
    pub fn for_row(row: u32) -> Self {
        usize::try_from(row)
            .ok()
            .and_then(|i| FOG_ROWS.get(i).copied())
            .unwrap_or(Self::Haze)
    }

    /// The fog colour of a draw with this blend equation; `None` is op 0.
    ///
    /// A pair no row names (possible through [`Blend::from_d3d`]) gets
    /// [`FogTarget::Haze`], as an out-of-range row does.
    #[must_use]
    pub const fn for_blend(blend: Option<Blend>) -> Self {
        use BlendFactor::{DestColour, InvSrcAlpha, InvSrcColour, One, SrcAlpha, SrcColour, Zero};
        let Some(Blend { src, dst }) = blend else {
            return Self::Haze;
        };
        match (src, dst) {
            // Rows 3, 4/19, 5/20, 6, 9, 11, 12, 15.
            (One, One | SrcAlpha | InvSrcColour | InvSrcAlpha)
            | (SrcAlpha | InvSrcAlpha, One)
            | (SrcColour | Zero, InvSrcColour) => Self::Black,
            // Rows 10, 13.
            (InvSrcColour, SrcColour) | (DestColour, Zero) => Self::White,
            // Row 14.
            (DestColour, SrcColour) => Self::Grey,
            _ => Self::Haze,
        }
    }

    /// [`FogTarget::shader_word`] of `blend`'s target, NEGATED for `ONE /
    /// SRCALPHA` (row 5): `mesh.frag` then fogs the alpha toward 1 as well.
    ///
    /// Row 5's override is BLACK (`0 + dst * a`), the identity only while
    /// `a = 1`; the colour alone fogged left a fully fogged pass multiplying
    /// the framebuffer by its texture alpha. A gold tree's row-5 pass (alpha
    /// ~0.15, map 36333) drew a black silhouette into
    /// the haze. Assumed: the client's rule -- every override is its row's
    /// identity, a fully fogged pass leaves the framebuffer untouched -- covers
    /// the alpha too.
    #[must_use]
    pub fn mesh_word(blend: Option<Blend>) -> f32 {
        let word = Self::for_blend(blend).shader_word();
        let row5 = blend
            .is_some_and(|b| matches!((b.src, b.dst), (BlendFactor::One, BlendFactor::SrcAlpha)));
        if row5 { -word } else { word }
    }

    /// [`FogTarget::mesh_word`] for a draw that is `unhazed` or not: an
    /// unhazed draw carries `UNHAZED_WORD` instead, whatever its blend.
    #[must_use]
    pub fn draw_word(blend: Option<Blend>, unhazed: bool) -> f32 {
        if unhazed {
            UNHAZED_WORD
        } else {
            Self::mesh_word(blend)
        }
    }

    /// The value `texture_flag.w` carries to `mesh.frag`: `0` = haze, else
    /// `1 + grey level`. Zero is haze so an unwritten word keeps the old fog.
    #[must_use]
    pub const fn shader_word(self) -> f32 {
        match self {
            Self::Haze => 0.0,
            Self::Black => 1.0,
            Self::White => 2.0,
            Self::Grey => 1.0 + 127.0 / 255.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::FogTarget::{self, Black, Grey, Haze, White};
    use crate::mesh::Blend;

    /// Fails on: the factor-pair key disagreeing with the row key for any row,
    /// through the same `blend(op)` the draw's `Blend` comes from, and on a row
    /// past 23 given anything but haze.
    #[test]
    fn for_blend_agrees_with_the_row_table() {
        for row in 0u32..24 {
            let blend = eden_assets::material::blend(row)
                .and_then(|r| Blend::from_d3d(r.src.d3d_value(), r.dst.d3d_value()));
            assert_eq!(
                FogTarget::for_blend(blend),
                FogTarget::for_row(row),
                "row {row}"
            );
        }
        for row in [24, 25, 0xFF, u32::MAX] {
            assert_eq!(FogTarget::for_row(row), Haze, "out-of-range row {row}");
        }
    }

    /// Fails on: haze not encoded as `0` (an unwritten word would stop fogging
    /// to the haze), or a grey level off `127/255`.
    #[test]
    fn the_shader_word_is_zero_for_haze_and_one_plus_the_level_otherwise() {
        for (target, level) in [(Black, 0.0), (White, 1.0), (Grey, 127.0 / 255.0)] {
            let word = target.shader_word();
            assert!(
                word > 0.5 && (word - 1.0 - level).abs() < 1e-6,
                "{target:?}"
            );
        }
        assert!(Haze.shader_word().abs() < 1e-6);
    }
}
