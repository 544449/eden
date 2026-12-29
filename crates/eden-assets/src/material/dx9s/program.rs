//! The whole `DX9S` chunk as the D3D9 device reads it: the sampler records,
//! the compiled `SHAD` programs, and every technique with its passes — what the
//! DX9S translator runs, and which technique the
//! client picks ([`choose_technique`]).
//!
//! Layout, offsets from each record's own magic, arrays self-relative
//! (`field address + i32 value`, then `entry address + i32 entry`):
//!
//! ```text
//! DX9S +0x04 size (end = chunk + size + 8)
//!      +0x08 sampler count  +0x0C sampler table   (sampler records)
//!      +0x10 shader count   +0x14 shader table    (SHAD)
//!      +0x18 technique count +0x1C technique table (TECH)
//! samp +0x00 texture slot   +0x04 state count  +0x08 state block (mask, values)
//! SHAD +0x08 token count    +0x0C tokens       +0x10 constant count
//!      +0x14 constant words (each >= 0x10000)  +0x18 constant names (C strings)
//! TECH +0x08 name           +0x10 pass count   +0x14 pass table
//!      +0x18 u16 / +0x1A u16: the device versions the technique needs
//! PASS +0x08 render-state count +0x0C render states (two masks, then values)
//!      +0x10 sampler count  +0x14 sampler indices   (into the sampler table)
//!      +0x18 pixel shader   +0x1C vertex shader     (into the shader table)
//!      +0x20 stage count (<= 7) +0x24 stage texcoord keys +0x28 stage transforms
//!      +0x2C flags          +0x30 cull / quality word
//! ```
//!
//! The client refuses a material any of whose arrays STARTS past the chunk's end, a
//! pass with more than 7 stages, or a constant word below `0x10000`, and the device
//! then draws no technique. **Stricter than the client** (no retail effect): an array
//! whose END passes the chunk (memory safety), a `SHAD`/`TECH`/`PASS` record without
//! its magic, and a pass render-state block whose count is not `popcount + 2`.
//! Unchecked: a sampler record's state count against its mask (the client requires
//! `count == popcount + 1`); the values are read by the mask alone. The client requires
//! the pixel shader's index to be below the shader count; a vertex shader index past
//! it means none. The technique pick is [`choose_technique`]. The sampler record's
//! `+0x00` slot and the `SHAD` constant table's meaning follow GWCA `AmatDx9.h`.
//!
//! Every address is kept relative to the chunk, so a self-relative field may
//! point backwards as long as it stays inside the chunk.
//!
//! Source: record names from GWCA `AmatDx9.h` (a fork), not upstream GWCA text.
//!
//! # Parser questions
//!
//! * **Minimum valid input:** an `'AMAT'` v4 header; no `DX9S` chunk is
//!   `Ok(None)`.
//! * **Maximum allocation:** every count is [`Cursor::bounded_count`]-checked
//!   against the chunk before a `Vec` is sized from it; names are capped at
//!   [`MAX_NAME`] bytes, and everything decoded is charged to one budget of
//!   [`DECODE_BYTES_PER_CHUNK_BYTE`] times the chunk, so entries aliasing one
//!   record cannot multiply it.
//! * **Truncation, unknown version, invalid offset:** a named [`Dx9sError`];
//!   nothing partial is returned — the client refuses the whole material.

use eden_core::Cursor;

use super::{Dx9sError, PASS_TAG, TECH_TAG, dx9s_chunk, rel};

/// A compiled program record's magic.
pub const SHAD_TAG: [u8; 4] = *b"SHAD";

/// The most bytes a technique or constant name is read for.
pub const MAX_NAME: usize = 64;

/// The client's limit on a pass's stage arrays.
pub const MAX_STAGES: usize = 7;

/// The client's floor on a `SHAD` constant word.
pub const MIN_CONSTANT_WORD: u32 = 0x1_0000;

// `DX9S` header.
const SAMPLER_COUNT_AT: usize = 0x08;
const SAMPLER_TABLE_AT: usize = 0x0C;
const SHADER_COUNT_AT: usize = 0x10;
const SHADER_TABLE_AT: usize = 0x14;
const TECH_COUNT_AT: usize = 0x18;
const TECH_TABLE_AT: usize = 0x1C;
// Sampler record.
const SAMPLER_SLOT_AT: usize = 0x00;
const SAMPLER_STATE_COUNT_AT: usize = 0x04;
const SAMPLER_STATES_AT: usize = 0x08;
// `SHAD`.
const SHAD_TOKEN_COUNT_AT: usize = 0x08;
const SHAD_TOKENS_AT: usize = 0x0C;
const SHAD_CONST_COUNT_AT: usize = 0x10;
const SHAD_CONST_WORDS_AT: usize = 0x14;
const SHAD_CONST_NAMES_AT: usize = 0x18;
// `TECH`.
const TECH_NAME_AT: usize = 0x08;
const TECH_PASS_COUNT_AT: usize = 0x10;
const TECH_PASS_TABLE_AT: usize = 0x14;
const TECH_NEEDS_AT: usize = 0x18;
// `PASS`.
const PASS_STATE_COUNT_AT: usize = 0x08;
const PASS_STATES_AT: usize = 0x0C;
const PASS_SAMPLER_COUNT_AT: usize = 0x10;
const PASS_SAMPLERS_AT: usize = 0x14;
const PASS_PIXEL_AT: usize = 0x18;
const PASS_VERTEX_AT: usize = 0x1C;
const PASS_STAGE_COUNT_AT: usize = 0x20;
const PASS_KEYS_AT: usize = 0x24;
const PASS_TRANSFORMS_AT: usize = 0x28;
const PASS_FLAGS_AT: usize = 0x2C;
const PASS_QUALITY_AT: usize = 0x30;

/// The most bytes a chunk may decode to (table entries, array words, state
/// values and name bytes) per byte of the chunk; retail decodes at most 0.86.
pub const DECODE_BYTES_PER_CHUNK_BYTE: usize = 4;

/// The render-state block's two presence masks (states 0..32, then 32..64).
const STATE_MASKS: usize = 2;

/// One `DX9S` chunk, read whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dx9sMaterial {
    /// The sampler records the passes index.
    pub samplers: Vec<SamplerRecord>,
    /// The compiled programs the passes index.
    pub shaders: Vec<Shader>,
    /// The techniques, in file order.
    pub techniques: Vec<Technique>,
}

/// One sampler record: which of the material's textures, and its sampler
/// states.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SamplerRecord {
    /// `+0x00`: assumed to be the material texture slot this sampler binds.
    pub slot: u32,
    /// `D3DSAMPLERSTATETYPE` (bit of the presence mask) and value,
    /// ascending; empty when the record carries none.
    pub states: Vec<(u8, u32)>,
}

/// One compiled D3D9 program (`SHAD`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shader {
    /// The D3D9 token stream, version token first.
    pub tokens: Vec<u32>,
    /// The constants the material sets by name: `(name, word)`. The word is
    /// `>= 0x10000`; Assumed: `(register count << 16) | register`.
    pub constants: Vec<(String, u32)>,
}

impl Shader {
    /// Whether the version token says pixel shader (`0xFFFF____`).
    #[must_use]
    pub fn is_pixel(&self) -> bool {
        /// The version token's type half: `0xFFFF` pixel, `0xFFFE` vertex.
        const TYPE_SHIFT: u32 = 16;
        const PIXEL: u32 = 0xFFFF;
        self.tokens
            .first()
            .is_some_and(|&version| version >> TYPE_SHIFT == PIXEL)
    }
}

/// One technique.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Technique {
    /// Its name, up to the first NUL (at most [`MAX_NAME`] bytes). The first
    /// byte is the quality tier ([`choose_technique`]).
    pub name: Vec<u8>,
    /// `+0x18` / `+0x1A`: the two device versions it needs; a device whose
    /// caps are below either skips it ([`choose_technique`]). Assumed: pixel-
    /// and vertex-shader version words.
    pub needs: [u16; 2],
    /// Its passes, in order.
    pub passes: Vec<Pass>,
}

/// One pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pass {
    /// `D3DRENDERSTATETYPE` (0..64) and value, ascending: the pass's own
    /// blend, alpha test and the rest.
    pub render_states: Vec<(u8, u32)>,
    /// Sampler `i`'s record, an index into [`Dx9sMaterial::samplers`].
    pub samplers: Vec<u32>,
    /// The pixel program, an index into [`Dx9sMaterial::shaders`].
    pub pixel_shader: u32,
    /// The vertex program, or `None` (an index past the table).
    pub vertex_shader: Option<u32>,
    /// Per stage, the texcoord key: `& 0xF` the mesh UV set, `& 0x18000` a
    /// texture transform (assumed).
    pub stage_keys: Vec<u32>,
    /// Per stage, the raw transform index into the model's table
    /// (`-1` or `(e & 0xFF) >= count` is none).
    pub stage_transforms: Vec<u32>,
    /// `+0x2C`.
    pub flags: u32,
    /// `+0x30`: the cull bits (`super::pass_cull_words`) and the fog-colour
    /// quality bits.
    pub quality: u32,
}

/// Reads the `DX9S` chunk of an `.amat` file whole, or `None` without one.
///
/// # Errors
///
/// Any [`Dx9sError`]: the client refuses the whole material for any of them.
pub fn read(amat: &[u8]) -> Result<Option<Dx9sMaterial>, Dx9sError> {
    let Some(chunk) = dx9s_chunk(amat)? else {
        return Ok(None);
    };
    let b = &mut Budget(
        chunk
            .remaining()
            .checked_mul(DECODE_BYTES_PER_CHUNK_BYTE)
            .ok_or(Dx9sError::OutsideChunk)?,
    );
    let samplers = table(&chunk, b, 0, SAMPLER_COUNT_AT, SAMPLER_TABLE_AT, None)?
        .into_iter()
        .map(|at| sampler_record(&chunk, b, at))
        .collect::<Result<Vec<_>, _>>()?;
    let shaders = table(
        &chunk,
        b,
        0,
        SHADER_COUNT_AT,
        SHADER_TABLE_AT,
        Some(SHAD_TAG),
    )?
    .into_iter()
    .map(|at| shader(&chunk, b, at))
    .collect::<Result<Vec<_>, _>>()?;
    let shader_count = u32::try_from(shaders.len()).map_err(|_| Dx9sError::OutsideChunk)?;
    let techniques = table(&chunk, b, 0, TECH_COUNT_AT, TECH_TABLE_AT, Some(TECH_TAG))?
        .into_iter()
        .map(|at| technique(&chunk, b, at, shader_count))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Some(Dx9sMaterial {
        samplers,
        shaders,
        techniques,
    }))
}

/// The technique the D3D9 device draws with, as the client picks it at shader
/// quality `quality` (`0` = none, `3` = the default) on a device whose two
/// version caps are `caps`:
///
/// * techniques whose [`Technique::needs`] exceed `caps` are skipped;
/// * walking the rest in file order, the first `'h'` at quality > 2, `'m'` at
///   quality > 1 or `'l'` at quality > 0 is taken — and so is the first one
///   with any OTHER name;
/// * if none is taken, the last one walked is.
#[must_use]
pub fn choose_technique(techniques: &[Technique], quality: u8, caps: [u16; 2]) -> Option<usize> {
    /// The quality above which `'h'` qualifies, and above which `'m'` does.
    const HIGH_ABOVE: u8 = 2;
    const MEDIUM_ABOVE: u8 = 1;
    if quality == 0 {
        return None;
    }
    let mut last = None;
    for (i, tech) in techniques.iter().enumerate() {
        if tech.needs[0] > caps[0] || tech.needs[1] > caps[1] {
            continue;
        }
        last = Some(i);
        let taken = match tech.name.first() {
            Some(b'h') => quality > HIGH_ABOVE,
            Some(b'm') => quality > MEDIUM_ABOVE,
            // `'l'` at any quality above 0, and any other name.
            _ => true,
        };
        if taken {
            return Some(i);
        }
    }
    last
}

/// `base + i * 4`, checked.
fn entry(base: usize, i: usize) -> Result<usize, Dx9sError> {
    i.checked_mul(4)
        .and_then(|off| off.checked_add(base))
        .ok_or(Dx9sError::OutsideChunk)
}

/// `record + field`, checked.
fn field(record: usize, offset: usize) -> Result<usize, Dx9sError> {
    record.checked_add(offset).ok_or(Dx9sError::OutsideChunk)
}

/// Bytes the chunk may still decode to: table entries may all alias one
/// record, which would otherwise be copied once per entry.
struct Budget(usize);

impl Budget {
    /// Spends `bytes`; [`Dx9sError::BadRecord`] once the budget is gone.
    fn charge(&mut self, bytes: usize) -> Result<(), Dx9sError> {
        self.0 = self.0.checked_sub(bytes).ok_or(Dx9sError::BadRecord)?;
        Ok(())
    }

    /// Spends `count` words.
    fn charge_words(&mut self, count: usize) -> Result<(), Dx9sError> {
        self.charge(count.checked_mul(4).ok_or(Dx9sError::BadRecord)?)
    }
}

/// The `u32` at `at` in the chunk.
fn word(chunk: &Cursor<'_>, at: usize) -> Result<u32, Dx9sError> {
    Ok(chunk.at(at)?.u32_le()?)
}

/// The count/table pair at `record + count_at` / `record + table_at`, each
/// entry followed to its record (whose magic must be `magic` when given).
fn table(
    chunk: &Cursor<'_>,
    b: &mut Budget,
    record: usize,
    count_at: usize,
    table_at: usize,
    magic: Option<[u8; 4]>,
) -> Result<Vec<usize>, Dx9sError> {
    let count = usize::try_from(word(chunk, field(record, count_at)?)?)
        .map_err(|_| Dx9sError::OutsideChunk)?;
    if count == 0 {
        return Ok(Vec::new());
    }
    let start = rel(chunk, field(record, table_at)?)?;
    let count = chunk.at(start)?.bounded_count(count, 4)?;
    b.charge_words(count)?;
    (0..count)
        .map(|i| {
            let at = rel(chunk, entry(start, i)?)?;
            if let Some(magic) = magic
                && chunk.window(at, 4).and_then(|mut w| w.array::<4>())? != magic
            {
                return Err(Dx9sError::BadRecord);
            }
            Ok(at)
        })
        .collect()
}

/// `count` `u32`s at the self-relative array `record + array_at`.
fn words(
    chunk: &Cursor<'_>,
    b: &mut Budget,
    record: usize,
    count: u32,
    array_at: usize,
) -> Result<Vec<u32>, Dx9sError> {
    let count = usize::try_from(count).map_err(|_| Dx9sError::OutsideChunk)?;
    if count == 0 {
        return Ok(Vec::new());
    }
    let mut cur = chunk.at(rel(chunk, field(record, array_at)?)?)?;
    let count = cur.bounded_count(count, 4)?;
    b.charge_words(count)?;
    (0..count).map(|_| Ok(cur.u32_le()?)).collect()
}

/// A presence-mask block at `at`: `masks` words of presence bits, then one
/// value per set bit, ascending. Refused when `count` (the block's declared
/// length in words) disagrees with the bits.
fn masked(
    chunk: &Cursor<'_>,
    b: &mut Budget,
    at: usize,
    masks: usize,
    count: Option<usize>,
) -> Result<Vec<(u8, u32)>, Dx9sError> {
    let mut cur = chunk.at(at)?;
    let present = (0..masks)
        .map(|_| cur.u32_le())
        .collect::<Result<Vec<_>, _>>()?;
    let bits: usize = present
        .iter()
        .map(|mask| usize::try_from(mask.count_ones()).unwrap_or(usize::MAX))
        .sum();
    if count.is_some_and(|count| bits.checked_add(masks) != Some(count)) {
        return Err(Dx9sError::BadRecord);
    }
    let bits = cur.bounded_count(bits, 4)?;
    b.charge_words(bits)?;
    let mut out = Vec::with_capacity(bits);
    for (word_index, mask) in present.iter().enumerate() {
        for bit in 0..u32::BITS {
            if mask >> bit & 1 == 0 {
                continue;
            }
            let state = word_index
                .checked_mul(usize::try_from(u32::BITS).map_err(|_| Dx9sError::BadRecord)?)
                .and_then(|base| base.checked_add(usize::try_from(bit).ok()?))
                .and_then(|state| u8::try_from(state).ok())
                .ok_or(Dx9sError::BadRecord)?;
            out.push((state, cur.u32_le()?));
        }
    }
    Ok(out)
}

fn sampler_record(
    chunk: &Cursor<'_>,
    b: &mut Budget,
    at: usize,
) -> Result<SamplerRecord, Dx9sError> {
    let slot = word(chunk, field(at, SAMPLER_SLOT_AT)?)?;
    let states = if word(chunk, field(at, SAMPLER_STATE_COUNT_AT)?)? == 0 {
        Vec::new()
    } else {
        masked(
            chunk,
            b,
            rel(chunk, field(at, SAMPLER_STATES_AT)?)?,
            1,
            None,
        )?
    };
    Ok(SamplerRecord { slot, states })
}

fn shader(chunk: &Cursor<'_>, b: &mut Budget, at: usize) -> Result<Shader, Dx9sError> {
    let token_count = word(chunk, field(at, SHAD_TOKEN_COUNT_AT)?)?;
    let tokens = words(chunk, b, at, token_count, SHAD_TOKENS_AT)?;
    if tokens.is_empty() {
        // The client requires a token stream.
        return Err(Dx9sError::BadRecord);
    }
    let count = word(chunk, field(at, SHAD_CONST_COUNT_AT)?)?;
    let constant_words = words(chunk, b, at, count, SHAD_CONST_WORDS_AT)?;
    if constant_words.iter().any(|&w| w < MIN_CONSTANT_WORD) {
        return Err(Dx9sError::BadRecord);
    }
    let names = if constant_words.is_empty() {
        Vec::new()
    } else {
        let start = rel(chunk, field(at, SHAD_CONST_NAMES_AT)?)?;
        (0..constant_words.len())
            .map(|i| {
                let name = c_string(chunk, b, rel(chunk, entry(start, i)?)?)?;
                Ok(String::from_utf8_lossy(&name).into_owned())
            })
            .collect::<Result<Vec<_>, Dx9sError>>()?
    };
    Ok(Shader {
        tokens,
        constants: names.into_iter().zip(constant_words).collect(),
    })
}

fn technique(
    chunk: &Cursor<'_>,
    b: &mut Budget,
    at: usize,
    shader_count: u32,
) -> Result<Technique, Dx9sError> {
    let name = c_string(chunk, b, rel(chunk, field(at, TECH_NAME_AT)?)?)?;
    let mut needs = chunk.at(field(at, TECH_NEEDS_AT)?)?;
    let needs = [needs.u16_le()?, needs.u16_le()?];
    let passes = table(
        chunk,
        b,
        at,
        TECH_PASS_COUNT_AT,
        TECH_PASS_TABLE_AT,
        Some(PASS_TAG),
    )?
    .into_iter()
    .map(|pass| pass_record(chunk, b, pass, shader_count))
    .collect::<Result<Vec<_>, _>>()?;
    Ok(Technique {
        name,
        needs,
        passes,
    })
}

fn pass_record(
    chunk: &Cursor<'_>,
    b: &mut Budget,
    at: usize,
    shader_count: u32,
) -> Result<Pass, Dx9sError> {
    let state_count = usize::try_from(word(chunk, field(at, PASS_STATE_COUNT_AT)?)?)
        .map_err(|_| Dx9sError::BadRecord)?;
    let render_states = if state_count == 0 {
        Vec::new()
    } else {
        masked(
            chunk,
            b,
            rel(chunk, field(at, PASS_STATES_AT)?)?,
            STATE_MASKS,
            Some(state_count),
        )?
    };
    let sampler_count = word(chunk, field(at, PASS_SAMPLER_COUNT_AT)?)?;
    let samplers = words(chunk, b, at, sampler_count, PASS_SAMPLERS_AT)?;
    let pixel_shader = word(chunk, field(at, PASS_PIXEL_AT)?)?;
    if pixel_shader >= shader_count {
        return Err(Dx9sError::BadRecord);
    }
    let vertex_shader =
        Some(word(chunk, field(at, PASS_VERTEX_AT)?)?).filter(|&vs| vs < shader_count);
    let stages = word(chunk, field(at, PASS_STAGE_COUNT_AT)?)?;
    if usize::try_from(stages).map_or(true, |n| n > MAX_STAGES) {
        return Err(Dx9sError::BadRecord);
    }
    Ok(Pass {
        render_states,
        samplers,
        pixel_shader,
        vertex_shader,
        stage_keys: words(chunk, b, at, stages, PASS_KEYS_AT)?,
        stage_transforms: words(chunk, b, at, stages, PASS_TRANSFORMS_AT)?,
        flags: word(chunk, field(at, PASS_FLAGS_AT)?)?,
        quality: word(chunk, field(at, PASS_QUALITY_AT)?)?,
    })
}

/// The NUL-terminated string at `at` in the chunk, at most [`MAX_NAME`]
/// bytes.
fn c_string(chunk: &Cursor<'_>, b: &mut Budget, at: usize) -> Result<Vec<u8>, Dx9sError> {
    let mut cur = chunk.at(at)?;
    let mut out = Vec::new();
    while out.len() < MAX_NAME {
        match cur.u8()? {
            0 => break,
            byte => out.push(byte),
        }
    }
    b.charge(out.len())?;
    Ok(out)
}

#[cfg(test)]
mod tests;
