//! The `DX9S` chunk of an `.amat` file: the one field Eden reads from it, the
//! per-pass **cull word** at `PASS +0x30`.
//!
//! A binary material drawn by the D3D9 device takes its `D3DRS_CULLMODE` from
//! here, not from its shader flags: the shader
//! flags of a binary shader never carry the `4`/`8` cull bits.
//!
//! Layout, offsets from the chunk's tag, self-relative arrays read as
//! `field address + i32 value`:
//!
//! ```text
//! DX9S  +0x18 technique count   +0x1C technique table (self-rel, u32 each, self-rel)
//! TECH  +0x00 'TECH'  +0x10 pass count  +0x14 pass table (same shape)
//! PASS  +0x00 'PASS'  +0x30 cull word: bit 0 -> D3DCULL_CCW, bit 1 -> D3DCULL_CW
//! ```
//!
//! `+0x2C` is not the cull word: the client reads the cull bits at `+0x30`.
//!
//! # Parser questions
//!
//! * **Minimum valid input:** an `'AMAT'` v4 header; no `DX9S` chunk is
//!   `Ok(None)`.
//! * **Maximum allocation:** one `u32` per pass of technique 0, a count
//!   [`Cursor::bounded_count`] has proved fits in the chunk.
//! * **Truncation, unknown version, invalid offset:** a named [`Dx9sError`];
//!   nothing partial is returned.

use eden_core::{Cursor, CursorError};

use super::amat::{AMAT_MAGIC, AMAT_VERSION};

/// The chunk tag.
pub const DX9S_TAG: [u8; 4] = *b"DX9S";

/// A technique record's magic (`0x48434554`).
pub const TECH_TAG: [u8; 4] = *b"TECH";

/// A pass record's magic (`0x53534150`).
pub const PASS_TAG: [u8; 4] = *b"PASS";

/// Where a pass keeps its cull word.
const PASS_CULL_AT: usize = 0x30;

/// The cull word of every pass of the technique the client draws with, in pass
/// order, or `None` for a file with no `DX9S` chunk or no technique.
///
/// **Technique 0.** The client takes the first technique whose name letter (`'h'`/`'m'`/`'l'`)
/// the quality setting allows and whose shader versions the device supports; at the highest
/// quality every letter qualifies, so it is the first one.
///
/// # Errors
///
/// Any [`Dx9sError`].
pub fn pass_cull_words(amat: &[u8]) -> Result<Option<Vec<u32>>, Dx9sError> {
    let Some(chunk) = dx9s_chunk(amat)? else {
        return Ok(None);
    };
    if chunk.at(0x18)?.u32_le()? == 0 {
        return Ok(None);
    }
    let tech = record(&chunk, 0x1C, 0, TECH_TAG)?;
    let passes = tech.at(0x10)?.u32_le()?;
    let passes = usize::try_from(passes).map_err(|_| Dx9sError::OutsideChunk)?;
    let passes = tech.bounded_count(passes, 4)?;
    (0..passes)
        .map(|i| {
            Ok(record(&tech, 0x14, i, PASS_TAG)?
                .at(PASS_CULL_AT)?
                .u32_le()?)
        })
        .collect::<Result<Vec<_>, Dx9sError>>()
        .map(Some)
}

/// Entry `i` of the self-relative table at `table_at` in `base`, followed to
/// the record it names, whose magic must be `magic`. Both hops stay inside
/// `base`'s window.
fn record<'a>(
    base: &Cursor<'a>,
    table_at: usize,
    i: usize,
    magic: [u8; 4],
) -> Result<Cursor<'a>, Dx9sError> {
    let table = rel(base, table_at)?;
    let slot = i
        .checked_mul(4)
        .and_then(|off| off.checked_add(table))
        .ok_or(Dx9sError::OutsideChunk)?;
    let target = rel(base, slot)?;
    let cur = base.at(target).map_err(|_| Dx9sError::OutsideChunk)?;
    if cur.window(0, 4).and_then(|mut w| w.array::<4>())? != magic {
        return Err(Dx9sError::BadRecord);
    }
    Ok(cur)
}

/// `field + *(i32*)field`, the address a self-relative field names.
fn rel(base: &Cursor<'_>, field: usize) -> Result<usize, Dx9sError> {
    let value = i64::from(base.at(field)?.i32_le()?);
    let field = i64::try_from(field).map_err(|_| Dx9sError::OutsideChunk)?;
    field
        .checked_add(value)
        .and_then(|at| usize::try_from(at).ok())
        .ok_or(Dx9sError::OutsideChunk)
}

/// The first `DX9S` chunk, tag included, as the client finds it.
fn dx9s_chunk(amat: &[u8]) -> Result<Option<Cursor<'_>>, Dx9sError> {
    let mut cur = Cursor::new(amat);
    if cur.array::<4>()? != AMAT_MAGIC || cur.u32_le()? != AMAT_VERSION {
        return Err(Dx9sError::NotAmat);
    }
    while !cur.is_empty() {
        let start = cur.position();
        let tag = cur.array::<4>()?;
        let len = usize::try_from(cur.u32_le()?).map_err(|_| Dx9sError::OutsideChunk)?;
        let whole = len.checked_add(8).ok_or(Dx9sError::OutsideChunk)?;
        let chunk = cur
            .window(start, whole)
            .map_err(|_| Dx9sError::OutsideChunk)?;
        cur.skip(len).map_err(|_| Dx9sError::OutsideChunk)?;
        if tag == DX9S_TAG {
            return Ok(Some(chunk));
        }
    }
    Ok(None)
}

/// Why a `DX9S` chunk was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Dx9sError {
    /// A read ran past the end of its window.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// Not an `'AMAT'` version 4 file.
    #[error("not an .amat v4 file")]
    NotAmat,
    /// A chunk or a self-relative array points outside its chunk.
    #[error("a DX9S offset lies outside its chunk")]
    OutsideChunk,
    /// A technique or pass record without its magic.
    #[error("a DX9S technique or pass record has the wrong magic")]
    BadRecord,
}

pub mod dds;
pub mod program;
pub mod ps;
pub mod vs;

#[cfg(test)]
mod tests;
