//! A `DX9S` pass's fixed-function state as the D3D9 device sets it before
//! the draw: blend, alpha test, fog colour,
//! per-sampler address / filter states, and which `ps_1_x` stages divide
//! their coordinate.
//!
//! * each presence bit `n` (`< 64`) of the pass's render-state block is render
//!   state `n` — D3D9's own numbering — and every state the previous pass set and
//!   this one does not is RESET to the device default. So a state is the block's value or that
//!   default, never a leftover;
//! * then `D3DRS_CULLMODE` from the pass's cull (`crate::cull_mode`), which
//!   overrides any block value;
//! * per sampler `i`: texture stage `i`'s `D3DTSS_TEXTURETRANSFORMFLAGS` =
//!   `D3DTTFF_PROJECTED` when stage `i` exists, its key is not `-1` and has bit
//!   `0x100`, else every stage state reset; then sampler `i`'s state block, the
//!   rest reset to the defaults;
//! * with fog on, `D3DRS_FOGCOLOR` from the quality word: no bit of `0x380`
//!   = the map haze, `0x80` black, else `0x100` `0xFF7F7F7F`, else white.
//!
//! What this module reads, it resolves; a state outside that set is refused
//! by name (none in retail): a wrong state draws a
//! plausible wrong picture. Values stay D3D9 numbers — `eden-cli` maps them
//! into the renderer's types, as it maps `crate::part_stages`.

use super::program::{Pass, SamplerRecord};

/// `D3DRS_ALPHATESTENABLE`.
pub const RS_ALPHA_TEST_ENABLE: u8 = 15;
/// `D3DRS_SRCBLEND`.
pub const RS_SRC_BLEND: u8 = 19;
/// `D3DRS_DESTBLEND`.
pub const RS_DEST_BLEND: u8 = 20;
/// `D3DRS_CULLMODE`: overridden by the pass's cull after the block.
pub const RS_CULL_MODE: u8 = 22;
/// `D3DRS_ALPHAREF`.
pub const RS_ALPHA_REF: u8 = 24;
/// `D3DRS_ALPHAFUNC`.
pub const RS_ALPHA_FUNC: u8 = 25;
/// `D3DRS_ALPHABLENDENABLE`.
pub const RS_ALPHA_BLEND_ENABLE: u8 = 27;

/// `D3DBLEND_ZERO` / `D3DBLEND_ONE`.
const BLEND_ZERO: u32 = 1;
const BLEND_ONE: u32 = 2;
/// `D3DCMP_ALWAYS`.
const CMP_ALWAYS: u32 = 8;

/// The Direct3D 9 device defaults of the render states read here, as the
/// D3D9 render-state documentation gives them: alpha test off, source blend
/// `ONE`, destination blend `ZERO`, alpha reference 0, alpha function
/// `ALWAYS`, blending off.
const RENDER_STATE_DEFAULTS: [(u8, u32); 6] = [
    (RS_ALPHA_TEST_ENABLE, 0),
    (RS_SRC_BLEND, BLEND_ONE),
    (RS_DEST_BLEND, BLEND_ZERO),
    (RS_ALPHA_REF, 0),
    (RS_ALPHA_FUNC, CMP_ALWAYS),
    (RS_ALPHA_BLEND_ENABLE, 0),
];

/// `D3DSAMP_ADDRESSU`.
pub const SS_ADDRESS_U: u8 = 1;
/// `D3DSAMP_ADDRESSV`.
pub const SS_ADDRESS_V: u8 = 2;
/// `D3DSAMP_MAGFILTER`.
pub const SS_MAG_FILTER: u8 = 5;
/// `D3DSAMP_MINFILTER`.
pub const SS_MIN_FILTER: u8 = 6;
/// `D3DSAMP_MIPFILTER`.
pub const SS_MIP_FILTER: u8 = 7;

/// `D3DTEXF_NONE` / `D3DTEXF_POINT`.
const TEXF_NONE: u32 = 0;
const TEXF_POINT: u32 = 1;

/// The device defaults of the sampler states read
/// here: `WRAP`, `WRAP`, `POINT`, `POINT`, `NONE`.
const SAMPLER_STATE_DEFAULTS: [(u8, u32); 5] = [
    (SS_ADDRESS_U, 1),
    (SS_ADDRESS_V, 1),
    (SS_MAG_FILTER, 1),
    (SS_MIN_FILTER, 1),
    (SS_MIP_FILTER, 0),
];

/// A stage key's `D3DTTFF_PROJECTED` request.
const KEY_PROJECTED: u32 = 0x100;
/// A stage key that names no stage.
const KEY_NONE: u32 = u32::MAX;

/// The quality word's fog-colour bits, and each override.
const FOG_BITS: u32 = 0x380;
const FOG_BLACK: u32 = 0x80;
const FOG_GREY: u32 = 0x100;

/// What a pass fogs toward (`D3DRS_FOGCOLOR`, set only with fog on).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassFog {
    /// The map haze: no bit of `0x380`.
    Haze,
    /// `0x00000000`: bit `0x80`.
    Black,
    /// `0xFF7F7F7F`: bit `0x100` without `0x80`.
    Grey,
    /// `0xFFFFFFFF`: bit `0x200` alone.
    White,
}

/// One sampler's resolved states, as D3D9 numbers, and the texture it reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SamplerState {
    /// The material texture slot (assumed).
    pub slot: u32,
    /// `D3DSAMP_ADDRESSU` / `ADDRESSV` (`D3DTEXTUREADDRESS`).
    pub address: [u32; 2],
    /// `D3DSAMP_MAGFILTER` / `MINFILTER` / `MIPFILTER` (`D3DTEXTUREFILTERTYPE`).
    pub filter: [u32; 3],
    /// The device forces anisotropy onto it ([`forced_anisotropy`]): its
    /// minification becomes anisotropic and its mip filter `LINEAR`, over
    /// `filter`.
    pub anisotropic: bool,
}

/// A pass's resolved fixed-function state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PassState {
    /// `(SRCBLEND, DESTBLEND)` when `ALPHABLENDENABLE` is set.
    pub blend: Option<(u32, u32)>,
    /// `(ALPHAFUNC, ALPHAREF)` when `ALPHATESTENABLE` is set.
    pub alpha_test: Option<(u32, u32)>,
    /// The fog colour.
    pub fog: PassFog,
    /// Sampler `i`'s states.
    pub samplers: Vec<SamplerState>,
    /// Bit `i`: stage `i` divides its coordinate by `.w` (`ps_1_x` `tex`).
    pub projected: u16,
}

/// A state this module does not read, by kind and number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnreadState {
    /// A `D3DRENDERSTATETYPE`.
    Render(u8),
    /// A `D3DSAMPLERSTATETYPE`, with the sampler.
    Sampler {
        /// The sampler.
        sampler: usize,
        /// The state.
        state: u8,
    },
}

/// `pass`'s state with `samplers` its resolved records.
///
/// # Errors
///
/// The first [`UnreadState`] a block sets.
pub fn pass_state(pass: &Pass, records: &[SamplerRecord]) -> Result<PassState, UnreadState> {
    let render = resolve(&pass.render_states, &RENDER_STATE_DEFAULTS, |state| {
        state == RS_CULL_MODE
    })
    .map_err(UnreadState::Render)?;
    let blend =
        (render(RS_ALPHA_BLEND_ENABLE) != 0).then(|| (render(RS_SRC_BLEND), render(RS_DEST_BLEND)));
    let alpha_test =
        (render(RS_ALPHA_TEST_ENABLE) != 0).then(|| (render(RS_ALPHA_FUNC), render(RS_ALPHA_REF)));
    let samplers = records
        .iter()
        .zip(forced_anisotropy(records))
        .enumerate()
        .map(|(sampler, (record, anisotropic))| {
            let state = resolve(&record.states, &SAMPLER_STATE_DEFAULTS, |_| false)
                .map_err(|state| UnreadState::Sampler { sampler, state })?;
            Ok(SamplerState {
                slot: record.slot,
                address: [state(SS_ADDRESS_U), state(SS_ADDRESS_V)],
                filter: [
                    state(SS_MAG_FILTER),
                    state(SS_MIN_FILTER),
                    state(SS_MIP_FILTER),
                ],
                anisotropic,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let projected = pass
        .stage_keys
        .iter()
        .take(samplers.len())
        .enumerate()
        .filter(|&(_, &key)| key != KEY_NONE && key & KEY_PROJECTED != 0)
        .fold(0_u16, |mask, (i, _)| {
            mask | 1_u16
                .checked_shl(u32::try_from(i).unwrap_or(u32::MAX))
                .unwrap_or(0)
        });
    Ok(PassState {
        blend,
        alpha_test,
        fog: fog(pass.quality),
        samplers,
        projected,
    })
}

/// Which samplers, in order, the device forces anisotropy onto. With the force armed
/// (graphics pref `0xC` = 1 and a level from pref `0x13`; OURS: Eden keeps it armed)
/// each sampler's block is checked by its PRESENCE bits: one that sets
/// `MINFILTER` `POINT`, `MIPFILTER` `NONE` / `POINT`, or a `MAXANISOTROPY`
/// above the level (a state this module refuses) is left alone and DISARMS
/// the force for every later sampler; any other gets `MINFILTER` anisotropic,
/// `MIPFILTER` `LINEAR`, `MAXANISOTROPY` the level. A state the block does not
/// set never stops it.
#[must_use]
pub fn forced_anisotropy(records: &[SamplerRecord]) -> Vec<bool> {
    let set = |record: &SamplerRecord, state: u8| {
        record
            .states
            .iter()
            .find(|&&(s, _)| s == state)
            .map(|&(_, v)| v)
    };
    let mut armed = true;
    records
        .iter()
        .map(|record| {
            if armed {
                let exempt = set(record, SS_MIN_FILTER) == Some(TEXF_POINT)
                    || matches!(set(record, SS_MIP_FILTER), Some(TEXF_NONE | TEXF_POINT));
                armed = !exempt;
            }
            armed
        })
        .collect()
}

/// The quality word's fog colour.
#[must_use]
pub const fn fog(quality: u32) -> PassFog {
    if quality & FOG_BITS == 0 {
        PassFog::Haze
    } else if quality & FOG_BLACK != 0 {
        PassFog::Black
    } else if quality & FOG_GREY != 0 {
        PassFog::Grey
    } else {
        PassFog::White
    }
}

/// A block over `defaults`: each read state is the block's value or its
/// default. A block state neither read nor `ignored` is returned as `Err`.
fn resolve(
    block: &[(u8, u32)],
    defaults: &[(u8, u32)],
    ignored: impl Fn(u8) -> bool,
) -> Result<impl Fn(u8) -> u32, u8> {
    if let Some(&(state, _)) = block
        .iter()
        .find(|&&(state, _)| !ignored(state) && !defaults.iter().any(|&(d, _)| d == state))
    {
        return Err(state);
    }
    let values: Vec<(u8, u32)> = defaults
        .iter()
        .map(|&(state, default)| {
            let set = block.iter().find(|&&(s, _)| s == state).map(|&(_, v)| v);
            (state, set.unwrap_or(default))
        })
        .collect();
    Ok(move |state: u8| {
        values
            .iter()
            .find(|&&(s, _)| s == state)
            .map_or(0, |&(_, v)| v)
    })
}

#[cfg(test)]
mod tests;
