//! Expanding a decoded block-compressed level to straight `R8G8B8A8`.
//!
//! [`AtexImage::decode_level_into`](super::AtexImage::decode_level_into)
//! stops at the client's in-memory **block** layout, and says why: the blocks
//! are what a GPU consumes, and expanding them there would quadruple the
//! bound. This module is that expansion, kept separate for
//! exactly that reason — **it exists for the CPU compositor, not for the
//! renderer.**
//!
//! The client blits between block-compressed textures and never expands them.
//! Eden does, because an RGBA blitter needs only the four op bit meanings (see
//! [`crate::composite::exec`]). Nothing here re-encodes to DXT; the round trip
//! is one-way by design.
//!
//! # Which formats expand, and which refuse
//!
//! | format | leading half | trailing half | expands? |
//! |---|---|---|---|
//! | `DXT1` | — | colour; punch-through keeps the midpoint colour at alpha 0 | yes |
//! | `DXT2`, `DXT3` | 4-bit explicit alpha | colour | yes |
//! | `DXT4`, `DXT5` | `BC4`-shaped interpolated alpha | colour | yes |
//! | `DXTA` | `BC4`-shaped interpolated value, in alpha | — (white) | yes |
//! | `DXTL` | `BC4`-shaped luminance, folded into `rgb` | colour | yes, opaque |
//! | `DXTN` | `BC4`-shaped value, into red | colour (green, blue) | yes, opaque |
//!
//! Every `DXTL` decode in the client writes `rgb = (c * L + 0x80) / 255` with
//! alpha forced to `255`. The client decodes `DXTN` as `DXT5` and then moves
//! the leading half's value into red, keeps green and blue, and sets alpha to
//! `255`. Every format expands; none is refused.
//!
//! **`DXT2` and `DXT4` are un-premultiplied, as the client does.** Their
//! decoders divide each channel by alpha when `a != 0`: `min(255, (c * 255 + a
//! / 2) / a)`.
//!
//! `DXTA` has one interpolated channel and **no colour half**. The client
//! decodes it as `(255, 255, 255, v)`: it writes `v << 24 | 0xFFFFFF` (not `(v,
//! v, v, v)`).
//!
//! # Untrusted input
//!
//! * **Minimum valid input:** one block — 8 bytes for `DXT1`/`DXTA`, 16 for
//!   the rest — with `width` and `height` in `1..=4`.
//! * **Maximum induced allocation: none.** `dst` is caller-supplied, exactly
//!   as [`AtexImage::decode_level_into`](super::AtexImage::decode_level_into)
//!   takes it, so the bound is the caller's own buffer. Size it from
//!   [`rgba8_len`], which is `4 * width * height` — the **decoded** bound,
//!   four times the block bound and eight times a `DXT1` level on disk.
//! * **Truncation** is [`RgbaError::SourceTooShort`]; a `dst` of the wrong
//!   length is [`RgbaError::DestinationSize`] and is **not partially
//!   filled**. There is no version word and no offset table in a block
//!   stream, so an unknown version and an invalid offset cannot arise here —
//!   both are already answered by the ATEX walk that produced the blocks.
//!
//! # Decode rules
//!
//! The block layouts are [`BlockLayout`](super::format::BlockLayout)'s. Endpoints expand by bit
//! replication, which equals the client's 5/6-bit tables. For `DXT4`, `DXT5` and `DXTL` the
//! interpolants follow the client's DXT4/5 decoder: rounded, and with both colour middles the
//! midpoint when `c0 <= c1`. The GPU's own DXT5 decode can differ by 1 there; this module follows
//! the CPU blitter. `DXTA`'s ramp rounds the same way. `DXT1`, `DXT2` and `DXT3` build the colour
//! palette the same way; `DXT1`'s punch-through index 3 is the midpoint colour with alpha 0, not
//! black. Their 4-bit alpha table is `nibble * 17`.

// Every arithmetic expression below is over an index or a channel already
// bounded by the loop that produced it: block coordinates bounded by the
// block counts, texel indices by a 2- or 3-bit mask, channel sums by 255.
// Checked operations would not protect anything here. The exemption is NOT
// extended to buffer offsets: every read of `blocks` and every write of `dst`
// goes through `get`/`get_mut`, and `clippy::indexing_slicing` stays on to
// enforce that. Same shape, and the same reason, as `subcode.rs`.
#![allow(clippy::arithmetic_side_effects, clippy::integer_division)]

use super::format::{BLOCK_DIM, TextureFormat};

/// Bytes per texel of the expanded output.
pub const RGBA8_TEXEL_BYTES: usize = 4;

/// Texels one block covers, in each dimension. [`BLOCK_DIM`] as a `usize`.
const BLOCK_SIDE: usize = 4;

/// Why an expansion failed.
///
/// Every variant carries **structural fields**, not formatted strings, so a
/// diagnostic can read the numbers without first knowing the variant.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum RgbaError {
    /// `dst` was not exactly [`rgba8_len`] bytes. Nothing was written.
    #[error("destination is {given} bytes, expected {expected}")]
    DestinationSize {
        /// What [`rgba8_len`] returns for this extent.
        expected: usize,
        /// What the caller supplied.
        given: usize,
    },
    /// The block stream is shorter than the extent requires.
    #[error("block stream is {given} bytes, expected {expected}")]
    SourceTooShort {
        /// Blocks the extent needs, times the format's block size.
        expected: usize,
        /// What the caller supplied.
        given: usize,
    },
    /// The extent's texel or block count does not fit `usize`.
    #[error("extent {width}x{height} overflows")]
    ExtentOverflow {
        /// The width that was asked for.
        width: u32,
        /// The height that was asked for.
        height: u32,
    },
}

/// Bytes an expansion of `width` x `height` writes, or `None` on overflow.
///
/// The caller sizes `dst` from this and nothing else; there is no variant of
/// [`expand_into`] that allocates.
#[must_use]
pub fn rgba8_len(width: u32, height: u32) -> Option<usize> {
    usize::try_from(width)
        .ok()?
        .checked_mul(usize::try_from(height).ok()?)?
        .checked_mul(RGBA8_TEXEL_BYTES)
}

/// Blocks a `width` x `height` level occupies, as `(across, down)`.
fn block_counts(width: u32, height: u32) -> Option<(usize, usize)> {
    let across = usize::try_from(width.checked_add(BLOCK_DIM - 1)? / BLOCK_DIM).ok()?;
    let down = usize::try_from(height.checked_add(BLOCK_DIM - 1)? / BLOCK_DIM).ok()?;
    Some((across, down))
}

/// Expands one decoded level to `R8G8B8A8`, row-major, top row first.
///
/// `blocks` is what
/// [`AtexImage::decode_level_into`](super::AtexImage::decode_level_into)
/// wrote — the client's in-memory block layout at this level's dimensions.
/// `dst` must be exactly [`rgba8_len`] bytes.
///
/// A zero-area level writes nothing and succeeds, which is what the composite
/// tables need: an empty [`Rect`](crate::composite::Rect) is reachable from
/// the shipped layouts.
///
/// # Errors
///
/// [`RgbaError::DestinationSize`], [`RgbaError::SourceTooShort`] and
/// [`RgbaError::ExtentOverflow`] as documented on each.
pub fn expand_into(
    format: TextureFormat,
    width: u32,
    height: u32,
    blocks: &[u8],
    dst: &mut [u8],
) -> Result<(), RgbaError> {
    let expected = rgba8_len(width, height).ok_or(RgbaError::ExtentOverflow { width, height })?;
    if dst.len() != expected {
        return Err(RgbaError::DestinationSize {
            expected,
            given: dst.len(),
        });
    }

    let (across, down) =
        block_counts(width, height).ok_or(RgbaError::ExtentOverflow { width, height })?;
    let block_bytes = usize::try_from(format.block_bytes()).unwrap_or(usize::MAX);
    let needed = across
        .checked_mul(down)
        .and_then(|n| n.checked_mul(block_bytes))
        .ok_or(RgbaError::ExtentOverflow { width, height })?;
    if blocks.len() < needed {
        return Err(RgbaError::SourceTooShort {
            expected: needed,
            given: blocks.len(),
        });
    }

    let layout = format.block_layout();
    let width = usize::try_from(width).unwrap_or(usize::MAX);
    let height = usize::try_from(height).unwrap_or(usize::MAX);
    let row_bytes = width * RGBA8_TEXEL_BYTES;

    for by in 0..down {
        for bx in 0..across {
            let at = (by * across + bx) * block_bytes;
            let Some(block) = blocks.get(at..at + block_bytes) else {
                // Unreachable: `needed` was checked above. Refusing rather
                // than panicking is this crate's rule for every parser.
                return Err(RgbaError::SourceTooShort {
                    expected: needed,
                    given: blocks.len(),
                });
            };

            let mut texels = [[0u8; 4]; 16];
            if layout.trailing {
                colour_half(
                    format,
                    half_at(block, layout.trailing_offset()),
                    &mut texels,
                );
            }
            if layout.leading {
                alpha_half(format, half_at(block, 0), &mut texels);
            }
            if matches!(format, TextureFormat::Dxt2 | TextureFormat::Dxt4) {
                unpremultiply(&mut texels);
            }

            // Clip at the level's edge: the last block row and column are
            // partial whenever a dimension is not a multiple of four, which
            // every mip chain reaches.
            for (row, quad) in texels.as_chunks::<BLOCK_SIDE>().0.iter().enumerate() {
                let y = by * BLOCK_SIDE + row;
                if y >= height {
                    break;
                }
                for (col, texel) in quad.iter().enumerate() {
                    let x = bx * BLOCK_SIDE + col;
                    if x >= width {
                        break;
                    }
                    let at = y * row_bytes + x * RGBA8_TEXEL_BYTES;
                    if let Some(slot) = dst.get_mut(at..at + RGBA8_TEXEL_BYTES) {
                        slot.copy_from_slice(texel);
                    }
                }
            }
        }
    }
    Ok(())
}

/// One 8-byte half of a block, copied out so the readers below index a
/// fixed-size array at constant offsets rather than a slice.
fn half_at(block: &[u8], offset: usize) -> [u8; 8] {
    let mut out = [0u8; 8];
    if let Some(src) = block.get(offset..offset + 8) {
        out.copy_from_slice(src);
    }
    out
}

/// Writes the RGB of one block's 16 texels, and — for `DXT1`'s punch-through
/// mode alone — their alpha.
fn colour_half(format: TextureFormat, half: [u8; 8], texels: &mut [[u8; 4]; 16]) {
    let c0 = u16::from_le_bytes([half[0], half[1]]);
    let c1 = u16::from_le_bytes([half[2], half[3]]);
    let bits = u32::from_le_bytes([half[4], half[5], half[6], half[7]]);

    let e0 = rgb565(c0);
    let e1 = rgb565(c1);

    // Every colour-half decoder of the client builds the palette the same way:
    // rounded thirds when `c1 < c0`, otherwise BOTH middles are the rounded
    // midpoint. Only `DXT1` punches through, and its index 3 keeps the midpoint
    // colour with alpha 0 rather than going black.
    let (e2, e3, a3) = if c1 < c0 {
        (blend(e0, e1, 2, 1, 3), blend(e1, e0, 2, 1, 3), 255u8)
    } else {
        let m = blend(e0, e1, 1, 1, 2);
        let a3 = if format == TextureFormat::Dxt1 {
            0
        } else {
            255
        };
        (m, m, a3)
    };

    for (i, texel) in texels.iter_mut().enumerate() {
        // `i < 16`, so the shift is at most 30 and the mask keeps the index
        // in `0..=3`.
        let (rgb, a) = match (bits >> (i * 2)) & 0x3 {
            0 => (e0, 255),
            1 => (e1, 255),
            2 => (e2, 255),
            _ => (e3, a3),
        };
        *texel = [rgb[0], rgb[1], rgb[2], a];
    }
}

/// Overwrites the alpha of one block — and, for `DXTA`, the whole texel.
fn alpha_half(format: TextureFormat, half: [u8; 8], texels: &mut [[u8; 4]; 16]) {
    match format {
        // Explicit 4-bit alpha, one nibble per texel, **low nibble first**.
        TextureFormat::Dxt2 | TextureFormat::Dxt3 => {
            let nibbles = half.iter().flat_map(|b| [b & 0x0F, b >> 4]);
            for (texel, nibble) in texels.iter_mut().zip(nibbles) {
                // 4 bits replicated into 8: `0xF` must reach `0xFF`, which a
                // plain `<< 4` does not.
                texel[3] = (nibble << 4) | nibble;
            }
        }
        // `BC4`-shaped: two endpoints and sixteen 3-bit indices.
        TextureFormat::Dxt4 | TextureFormat::Dxt5 => {
            let table = alpha_table(half[0], half[1]);
            for (texel, index) in texels.iter_mut().zip(alpha_indices(half)) {
                texel[3] = table.get(index).copied().unwrap_or(0);
            }
        }
        // No colour half exists. The client's DXTA decoder
        // writes `v << 24 | 0xFFFFFF`: white,
        // with the value in alpha.
        TextureFormat::Dxta => {
            let table = alpha_table(half[0], half[1]);
            for (texel, index) in texels.iter_mut().zip(alpha_indices(half)) {
                let v = table.get(index).copied().unwrap_or(0);
                *texel = [255, 255, 255, v];
            }
        }
        // The leading half is luminance, folded into the colour and dropped:
        // the client's DXT4/5 decoder
        // writes `(c * L + 0x80) / 0xff | 0xff000000`, the same
        // as the DXTL-to-RGBA blit.
        TextureFormat::Dxtl => {
            let table = alpha_table(half[0], half[1]);
            for (texel, index) in texels.iter_mut().zip(alpha_indices(half)) {
                let l = u16::from(table.get(index).copied().unwrap_or(0));
                for c in &mut texel[..3] {
                    // At most (255 * 255 + 128) / 255 = 255, so the quotient
                    // is a byte and the `unwrap_or` is unreachable.
                    *c = u8::try_from((u16::from(*c) * l + 0x80) / 0xFF).unwrap_or(0);
                }
                texel[3] = 255;
            }
        }
        // A swizzled normal map: the client's DXT4/5 blitter writes `v & 0xFFFF |
        // (v >> 8) & 0xFF0000 | 0xFF000000` — red takes the leading half's value,
        // green and blue stay, alpha is 255.
        TextureFormat::Dxtn => {
            let table = alpha_table(half[0], half[1]);
            for (texel, index) in texels.iter_mut().zip(alpha_indices(half)) {
                texel[0] = table.get(index).copied().unwrap_or(0);
                texel[3] = 255;
            }
        }
        // `Dxt1` has no leading half.
        TextureFormat::Dxt1 => {}
    }
}

/// The eight values a `BC4`-shaped half interpolates between.
///
/// Two shapes, chosen by `a0 > a1`: six interpolated steps, or four plus the
/// `0` and `255` sentinels. Same comparison as the colour half's, opposite
/// consequence — which is why they are separate functions.
///
/// Interpolants round, adding `steps / 2` before dividing — `(… + 3) / 7` and
/// `(… + 2) / 5` — as both the DXT4/5 decoder and the DXTA decoder do.
fn alpha_table(a0: u8, a1: u8) -> [u8; 8] {
    let f0 = u16::from(a0);
    let f1 = u16::from(a1);
    let mut table = [a0, a1, 0, 0, 0, 0, 0, 0];
    let (steps, count) = if a0 > a1 {
        (7u16, 6usize)
    } else {
        (5u16, 4usize)
    };
    for (i, slot) in table.iter_mut().enumerate().skip(2).take(count) {
        let n = u16::try_from(i).unwrap_or(1) - 1;
        // ((steps - n) * a0 + n * a1) / steps, both published ramps at once.
        // The quotient is a weighted mean of two bytes, so it cannot exceed
        // 255 and the `unwrap_or` is unreachable.
        *slot = u8::try_from(((steps - n) * f0 + n * f1 + steps / 2) / steps).unwrap_or(0);
    }
    if a0 <= a1 {
        table[6] = 0;
        table[7] = 255;
    }
    table
}

/// The sixteen 3-bit indices of a `BC4`-shaped half.
///
/// Read as **two independent 24-bit little-endian triples**, eight indices
/// each — the published layout, and the reason this is not one 48-bit shift.
fn alpha_indices(half: [u8; 8]) -> [usize; 16] {
    let lo = u32::from_le_bytes([half[2], half[3], half[4], 0]);
    let hi = u32::from_le_bytes([half[5], half[6], half[7], 0]);
    let mut out = [0usize; 16];
    for (i, slot) in out.iter_mut().enumerate() {
        let (word, within) = if i < 8 { (lo, i) } else { (hi, i - 8) };
        // `within < 8`, so the shift is at most 21 and the mask keeps the
        // result in `0..=7`.
        *slot = usize::try_from((word >> (within * 3)) & 0x7).unwrap_or(0);
    }
    out
}

/// `RGB565` to `RGB888`, replicating the high bits so that a full-scale
/// endpoint reaches `255` rather than `248`.
fn rgb565(c: u16) -> [u8; 3] {
    let r = u8::try_from((c >> 11) & 0x1F).unwrap_or(0);
    let g = u8::try_from((c >> 5) & 0x3F).unwrap_or(0);
    let b = u8::try_from(c & 0x1F).unwrap_or(0);
    [
        (r << 3) | (r >> 2),
        (g << 2) | (g >> 4),
        (b << 3) | (b >> 2),
    ]
}

/// `(wa * a + wb * b + 1) / total`, per channel — the client's rounding. With
/// `total >= 2` the quotient cannot exceed the larger byte, so it is always a
/// byte and the `unwrap_or` is unreachable.
fn blend(a: [u8; 3], b: [u8; 3], wa: u16, wb: u16, total: u16) -> [u8; 3] {
    let mut out = [0u8; 3];
    for (slot, (x, y)) in out.iter_mut().zip(a.iter().zip(b.iter())) {
        *slot = u8::try_from((wa * u16::from(*x) + wb * u16::from(*y) + 1) / total).unwrap_or(0);
    }
    out
}

/// Undoes `DXT2`'s and `DXT4`'s premultiplied alpha, as the client's DXT2 and
/// DXT4/5 decoders do: for `a != 0`, each channel becomes `min(255, (c * 255 +
/// a / 2) / a)`; a texel with `a == 0` is left as decoded.
fn unpremultiply(texels: &mut [[u8; 4]; 16]) {
    for texel in texels {
        let a = u32::from(texel[3]);
        if a == 0 {
            continue;
        }
        for c in &mut texel[..3] {
            let v = (u32::from(*c) * 255 + a / 2) / a;
            *c = u8::try_from(v.min(255)).unwrap_or(u8::MAX);
        }
    }
}

#[cfg(test)]
mod tests;
