use super::{
    LIGHT_HALVE, MF_INVALID, SF_CULL_NONE, SF_MOD2X, binary_shader_flags, lighting_request,
};
use crate::cull_mode::{self, Cull};

/// **Each model-material bit lands where the client puts it, and an asserted
/// bit is refused**: `0x80` → `0x10`, `1` → `2`, `0x40` → `0x100`, `0x20` →
/// `0x80`, `0x4000` → `0x1000`, every other bit nothing, every bit of
/// `0x718418` `None`. Fails on a bit crossed, dropped or invented, or an
/// asserted word accepted.
#[test]
fn the_material_flags_become_the_creators_shader_flags() {
    for bit in (0..32).map(|n| 1_u32 << n) {
        let want = match bit {
            0x80 => Some(0x10),
            0x1 => Some(0x2),
            0x40 => Some(0x100),
            0x20 => Some(0x80),
            0x4000 => Some(0x1000),
            _ if bit & MF_INVALID != 0 => None,
            _ => Some(0),
        };
        assert_eq!(binary_shader_flags(bit), want, "mf {bit:#x}");
    }
    assert_eq!(binary_shader_flags(0x40e1), Some(0x1192));
    assert_eq!(binary_shader_flags(0x4000 | 0x10), None);
}

/// **For a `DX9S` pass the flag word only ever disables the cull, which is
/// `cull_mode::binary`'s rule**: the client takes the shader's `4` / `8` /
/// `0x10` (CCW / CW / NONE) over the pass word's bit 0 / 1 (CCW / CW, else
/// NONE); no material word yields `4` or `8`, so over every material bit and
/// pass word the two agree. Fails on a material bit producing `4` / `8`, or
/// `cull_mode::binary` drifting from the device's rule.
#[test]
fn the_cull_override_is_cull_modes_binary_rule() {
    ///The device's choice.
    fn device(sf: u32, word: u32) -> Cull {
        if sf & 4 != 0 {
            Cull::Ccw
        } else if sf & 8 != 0 {
            Cull::Cw
        } else if sf & SF_CULL_NONE != 0 {
            Cull::None
        } else if word & 1 != 0 {
            Cull::Ccw
        } else if word & 2 != 0 {
            Cull::Cw
        } else {
            Cull::None
        }
    }
    for mf in (0..32).map(|n| 1_u32 << n).chain([0, 0x80 | 0x4000]) {
        let Some(sf) = binary_shader_flags(mf) else {
            continue;
        };
        assert_eq!(sf & (4 | 8), 0, "mf {mf:#x}");
        for word in 0..4 {
            assert_eq!(
                cull_mode::binary(mf, Some(word)),
                device(sf, word),
                "mf {mf:#x}, pass word {word}"
            );
        }
    }
}

/// **The halved-output bit joins the request exactly when the shader is
/// mod2x** (`| 0x10` on `& 0x1000`), the pass's own bits
/// kept. Fails when the bit is always or never set, or the pass bits are
/// dropped.
#[test]
fn a_mod2x_shader_halves_the_lighting_request() {
    assert_eq!(lighting_request(3, 0), 3);
    assert_eq!(lighting_request(3, SF_MOD2X), 3 | LIGHT_HALVE);
    assert_eq!(lighting_request(1, SF_CULL_NONE | 0x2), 1);
    let mf_mod2x = binary_shader_flags(0x4000).expect("a valid word");
    assert_eq!(lighting_request(1, mf_mod2x), 1 | LIGHT_HALVE);
}
