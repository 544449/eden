//! A model material's face-cull mode, as the client derives it.
//!
//! The client culls by default: `D3DRS_CULLMODE` is written on every draw, and
//! two-sidedness is opt-in per material.
//!
//! * **Layered** (the normal shader): material flag `0x80` gives shader flag
//!   `0x10`, else `0x200000` gives `8`, else `4`; `4` is `D3DCULL_CCW`, `8` is
//!   `D3DCULL_CW`, else NONE.
//! * **Binary** (`.amat`): the shader flags never carry `4`/`8`. The D3D9
//!   device takes the cull from the `DX9S` pass word instead: material flag
//!   `0x80` (shader `0x10`) forces NONE, else pass word bit 0 is CCW, bit 1 CW,
//!   neither NONE. Without a `DX9S` technique the fixed-function path reads the
//!   shader flags alone: NONE.
//!
//! `mf` is the material record's flags
//! (`eden_assets::material::MaterialFlags`); the material lookup's extra key
//! flags (`0x2`/`0x100`/`0x800`/`0x1000`) cannot reach either cull bit.
//!
//! Source: GWToolbox++ (layered rule).

pub use eden_assets::material::Cull;

/// The material flag that disables culling.
pub const DISABLE_CULLING: u32 = 0x80;

/// The material flag that selects `D3DCULL_CW` on a layered material.
pub const CULL_CW: u32 = 0x0020_0000;

/// A layered material's cull, from its material flags.
#[must_use]
pub const fn layered(mf: u32) -> Cull {
    if mf & DISABLE_CULLING != 0 {
        Cull::None
    } else if mf & CULL_CW != 0 {
        Cull::Cw
    } else {
        Cull::Ccw
    }
}

/// A binary material's cull, from its material flags and its `DX9S`
/// technique's pass-0 cull word (`None` without a `DX9S` technique).
#[must_use]
pub const fn binary(mf: u32, pass_word: Option<u32>) -> Cull {
    match pass_word {
        _ if mf & DISABLE_CULLING != 0 => Cull::None,
        Some(word) if word & 1 != 0 => Cull::Ccw,
        Some(word) if word & 2 != 0 => Cull::Cw,
        _ => Cull::None,
    }
}

#[cfg(test)]
mod tests {
    use super::{Cull, binary, layered};

    #[test]
    fn layered_culls_ccw_unless_the_material_opts_out() {
        assert_eq!(layered(0), Cull::Ccw);
        assert_eq!(layered(0x0002_0000 | 0x40), Cull::Ccw);
        assert_eq!(layered(0x80), Cull::None);
        assert_eq!(layered(0x0020_0000), Cull::Cw);
        // 0x80 outranks 0x200000.
        assert_eq!(layered(0x0020_0080), Cull::None);
    }

    #[test]
    fn binary_takes_the_pass_word_and_mf_0x80_outranks_it() {
        assert_eq!(binary(0, Some(1)), Cull::Ccw);
        assert_eq!(binary(0, Some(2)), Cull::Cw);
        assert_eq!(binary(0, Some(3)), Cull::Ccw, "bit 0 is tested first");
        assert_eq!(binary(0, Some(0)), Cull::None);
        assert_eq!(binary(0, Some(0xFFFF_FFFC)), Cull::None);
        assert_eq!(binary(0x80, Some(1)), Cull::None);
        // No DX9S technique: the fixed-function path, no cull bit reachable.
        assert_eq!(binary(0, None), Cull::None);
    }
}
