//! The binary shader's flag word and what the D3D9 device takes from it for a
//! `DX9S` pass: the lighting request's mod2x bit.
//!
//! * In the flag word, `& 4` / `& 8` / `& 0x10` override the pass's cull (CCW /
//!   CW / NONE — `crate::cull_mode::binary`), and `& 0x1000` ORs `0x10` (the
//!   halved-output bit) into the pass's lighting request ([`lighting_request`]).
//! * The word is made at material load from the model
//!   material's flags `mf` ([`binary_shader_flags`]; the client requires
//!   `mf & 0x718418` to be clear), and the parameter parse ORs the eight `GRMT`
//!   bits (`eden_assets::material::amat::GRMT_SHADER_FLAG_MAP`), none of
//!   which is `4`, `8`, `0x10` or `0x1000`. So for a `DX9S` pass the cull
//!   override is only NONE (`mf & 0x80`) and the mod2x request only
//!   `mf & 0x4000`.

/// `mf` bits the client requires clear.
pub const MF_INVALID: u32 = 0x0071_8418;
/// `mf` `GR_MATERIAL_DISABLE_CULLING` → shader `0x10`.
const MF_DISABLE_CULLING: u32 = 0x80;
/// `mf` bits → shader bits, in the client's order.
const MF_TO_SHADER: [(u32, u32); 5] = [
    (MF_DISABLE_CULLING, SF_CULL_NONE),
    (0x1, 0x2),
    (0x40, 0x100),
    (0x20, 0x80),
    (0x4000, SF_MOD2X),
];

/// Shader flag: the pass draws two-sided (`D3DCULL_NONE`).
pub const SF_CULL_NONE: u32 = 0x10;
/// Shader flag: the pass's lighting output is halved (it ORs
/// [`LIGHT_HALVE`] into its request).
pub const SF_MOD2X: u32 = 0x1000;
/// The lighting request's halved-output bit.
pub const LIGHT_HALVE: u32 = 0x10;

/// The binary shader's flag word for model material flags `mf`, without the
/// file's `GRMT` bits (none of which a `DX9S` pass reads); `None` where the
/// client refuses.
#[must_use]
pub fn binary_shader_flags(mf: u32) -> Option<u32> {
    (mf & MF_INVALID == 0).then(|| {
        MF_TO_SHADER
            .iter()
            .filter(|&&(from, _)| mf & from != 0)
            .fold(0, |flags, &(_, to)| flags | to)
    })
}

/// The lighting request the generator gets for a pass: its flags, with
/// [`LIGHT_HALVE`] when the shader carries [`SF_MOD2X`].
///
#[must_use]
pub const fn lighting_request(pass_flags: u32, shader_flags: u32) -> u32 {
    if shader_flags & SF_MOD2X != 0 {
        pass_flags | LIGHT_HALVE
    } else {
        pass_flags
    }
}

#[cfg(test)]
mod tests;
