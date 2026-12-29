//! The download-time terrain-tile bloat, the terrain texture bloat:
//! a served `ATTX` (a 256×256 `DXT3`
//! tile) to the file the client stores —
//!
//! 1. the tile, its chain regenerated from level 0 at sharpness `0` and
//!    packed as `ATTX` (the `0x10` terrain stage on level 0);
//! 2. an `ffna` container of type 7 holding a 128×128 `DXT3` "lo-res"
//!    composite as a 4-level DDS (chunk 1) and the tile's 1×1 colour as
//!    `R5G6B5` (chunk 2);
//! 3. a 12-byte trailer `{u32 attxBytes, u32 0, u32 0x4154_5458}`.
//!
//! The lo-res composite: level 2 of the tile (64×64), and a copy of it with
//! every block rotated 180° and the block grid turned about block `(7, 7)`,
//! each with its own chain; sixteen 32×32 quadrants of the two copied into a
//! 4×4 grid, seven of them with a second quadrant alpha-blended over
//! (the DXT2/3 blend); per level, the grid stored tile by tile
//! (the lo-res data conversion).
//!
//! A served file that is not a 256×256 `DXT3` is stored as served
//! (the image load or the gate fails, the output stays empty, and the
//! write step keeps stream 0).
//!
//! The block remaps and the DXT2/3 blend's 16×256 product table are formulas: `(x·k + 8) /
//! 15` for `k < 8`, `x − that(15 − k)` above.
//!
//! # Untrusted input
//!
//! The served file is parsed under [`DEFAULT_DIMENSION_CAP`] and must be
//! exactly 256×256, so every allocation is fixed: the tile's chain (about
//! 87 KiB of blocks and 256 KiB of texels per level), the lo-res images and
//! the output (bounded by the chain's literals plus 22 KiB). Truncated or
//! malformed input stores as served.

// Block indices below are bounded by the fixed 256/128/64 grids; the
// arithmetic is the client's integer colour math on bytes.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::integer_division,
    reason = "fixed-size block grids and the client's unsigned byte colour arithmetic"
)]

use super::atex_write::encode_attx;
use super::bloat::mip_chain;
use super::dxt_encode::{AlphaEnc, AlphaMod, compress_block};
use super::{AtexImage, DEFAULT_DIMENSION_CAP, TextureFormat};
use crate::map::bloat::IntensityRounding;

/// The one tile size the gate admits, both axes.
const TILE: u16 = 256;
/// A `DXT3` block.
const BLOCK: usize = 16;
/// Levels of the lo-res image stored.
const LO_LEVELS: usize = 4;
/// The trailer's last word (`'ATTX'`).
const TRAILER_TAG: u32 = 0x4154_5458;
/// The `ffna` container type 7.
const RIFF_TYPE: u8 = 7;
/// Chunk ids of the lo-res DDS and the colour.
const CHUNK_LO_RES: u32 = 1;
const CHUNK_COLOUR: u32 = 2;

/// One composite source quadrant: of the rotated copy or of the tile's
/// level 2, and which 32×32 quarter (`x = q & 1`, `y = q >> 1`).
#[derive(Clone, Copy)]
struct Quad {
    rotated: bool,
    q: usize,
}

const fn r(q: usize) -> Quad {
    Quad { rotated: true, q }
}

const fn o(q: usize) -> Quad {
    Quad { rotated: false, q }
}

/// The client's composite table: per grid tile, row-major, the quadrant copied and the
/// one blended over it.
const COMPOSITE: [(Quad, Option<Quad>); 16] = [
    (r(0), Some(o(0))),
    (r(3), None),
    (o(1), None),
    (r(0), None),
    (r(1), None),
    (o(2), None),
    (r(1), Some(o(1))),
    (o(2), Some(o(1))),
    (o(3), None),
    (r(3), Some(o(3))),
    (r(2), None),
    (r(0), Some(o(3))),
    (o(0), None),
    (o(0), Some(r(3))),
    (o(0), Some(o(1))),
    (r(2), Some(o(2))),
];

/// The terrain texture bloat: the served `ATTX` to the file the client stores, or
/// `None` when the client stores it as served (not a 256×256 `DXT3`, or
/// malformed).
#[must_use]
pub fn bloat_attx(served: &[u8]) -> Option<Vec<u8>> {
    bloat_attx_as(served, IntensityRounding::default())
}

/// [`bloat_attx`] as a client rounding as `rounding` writes it.
#[must_use]
pub fn bloat_attx_as(served: &[u8], rounding: IntensityRounding) -> Option<Vec<u8>> {
    let image = AtexImage::parse(served, DEFAULT_DIMENSION_CAP).ok()?;
    let desc = image.desc();
    if desc.format != TextureFormat::Dxt3 || desc.width != TILE || desc.height != TILE {
        return None;
    }
    let mut level0 = vec![0u8; usize::try_from(desc.level_bytes(0)).ok()?];
    image.decode_level_into(0, &mut level0).ok()?;
    let chain = mip_chain(TextureFormat::Dxt3, (TILE, TILE), &[level0], 0.0, rounding)?;
    let refs: Vec<&[u8]> = chain.iter().map(Vec::as_slice).collect();
    let mut out = encode_attx(TextureFormat::Dxt3, TILE, TILE, &refs);
    let attx_bytes = u32::try_from(out.len()).ok()?;

    let lo_res = lo_res_dds(&chain, rounding)?;
    let colour = colour_565(chain.get(8)?.get(..BLOCK)?);
    out.extend_from_slice(b"ffna");
    out.push(RIFF_TYPE);
    for (id, bytes) in [
        (CHUNK_LO_RES, lo_res.as_slice()),
        (CHUNK_COLOUR, &colour.to_le_bytes()),
    ] {
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&u32::try_from(bytes.len()).ok()?.to_le_bytes());
        out.extend_from_slice(bytes);
    }
    for word in [attx_bytes, 0, TRAILER_TAG] {
        out.extend_from_slice(&word.to_le_bytes());
    }
    Some(out)
}

/// The client's lo-res builder: the lo-res image as the DDS file chunk 1 holds.
fn lo_res_dds(chain: &[Vec<u8>], rounding: IntensityRounding) -> Option<Vec<u8>> {
    let rotated0 = rotated(chain.get(2)?);
    let rotated = mip_chain(TextureFormat::Dxt3, (64, 64), &[rotated0], 0.0, rounding)?;
    let mut levels = Vec::with_capacity(LO_LEVELS);
    for level in 0..LO_LEVELS {
        let original = chain.get(2 + level)?;
        let grid = composite(level, rotated.get(level)?, original);
        levels.push(by_tile(level, &grid));
    }
    Some(dds(128, 128, &levels))
}

/// The rotated copy of level 2: block `(x, y)` to `((7 − x) mod 16,
/// (7 − y) mod 16)`, its sixteen alphas and sixteen
/// indices in reverse order, endpoints kept.
fn rotated(level2: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; level2.len()];
    for (i, src) in level2.as_chunks::<BLOCK>().0.iter().enumerate().take(256) {
        let (row, col) = (i >> 4, i & 15);
        let dest = (7usize.wrapping_sub(row) & 15) << 4 | (7usize.wrapping_sub(col) & 15);
        let alpha = u64::from_le_bytes(src[..8].try_into().unwrap_or_default());
        let indices = u32::from_le_bytes(src[12..16].try_into().unwrap_or_default());
        let (mut alpha_rev, mut index_rev) = (0u64, 0u32);
        for k in 0..16 {
            alpha_rev |= ((alpha >> (4 * k)) & 0xF) << (4 * (15 - k));
            index_rev |= ((indices >> (2 * k)) & 3) << (2 * (15 - k));
        }
        let block = &mut out[dest * BLOCK..(dest + 1) * BLOCK];
        block[..8].copy_from_slice(&alpha_rev.to_le_bytes());
        block[8..12].copy_from_slice(&src[8..12]);
        block[12..].copy_from_slice(&index_rev.to_le_bytes());
    }
    out
}

/// The client's composite at one level: the 4×4 grid of [`COMPOSITE`] quadrants,
/// the image blit copying blocks (flag 0) or blending them (flag 1).
fn composite(level: usize, rotated: &[u8], original: &[u8]) -> Vec<u8> {
    let t = 8 >> level;
    let (dw, sw) = (4 * t, 2 * t);
    let mut grid = vec![0u8; dw * dw * BLOCK];
    for (n, &(first, over)) in COMPOSITE.iter().enumerate() {
        let (row, col) = (n / 4, n % 4);
        for (quad, blend) in [(Some(first), false), (over, true)] {
            let Some(quad) = quad else { continue };
            let src = if quad.rotated { rotated } else { original };
            let (qx, qy) = ((quad.q & 1) * t, (quad.q >> 1) * t);
            for yy in 0..t {
                for xx in 0..t {
                    let s = ((qy + yy) * sw + qx + xx) * BLOCK;
                    let d = ((row * t + yy) * dw + col * t + xx) * BLOCK;
                    let Some(s) = src.get(s..s + BLOCK) else {
                        continue;
                    };
                    let dst = &mut grid[d..d + BLOCK];
                    if blend {
                        blend_block(dst, s);
                    } else {
                        dst.copy_from_slice(s);
                    }
                }
            }
        }
    }
    grid
}

/// The palette of a colour half as the blend decodes it: bit-replicated
/// endpoints, then `(2a + b + 1) / 3` and
/// `(a + 2b + 1) / 3` when `color1 < color0`, else `(a + b + 1) / 2` twice.
fn palette(c0: u16, c1: u16) -> [[u32; 3]; 4] {
    let expand = |c: u16| {
        let (r, g, b) = (
            u32::from(c >> 11),
            u32::from((c >> 5) & 0x3F),
            u32::from(c & 0x1F),
        );
        [b << 3 | b >> 2, g << 2 | g >> 4, r << 3 | r >> 2]
    };
    let (a, b) = (expand(c0), expand(c1));
    let mix = |f: &dyn Fn(u32, u32) -> u32| [f(a[0], b[0]), f(a[1], b[1]), f(a[2], b[2])];
    if c1 < c0 {
        [
            a,
            b,
            mix(&|x, y| (2 * x + y + 1) / 3),
            mix(&|x, y| (x + 2 * y + 1) / 3),
        ]
    } else {
        let avg = mix(&|x, y| (x + y).div_ceil(2));
        [a, b, avg, avg]
    }
}

/// `x · k / 15` as the blend's table rounds it; the two weights of a texel
/// sum to `x` exactly.
const fn weigh(k: u32, x: u32) -> u32 {
    if k < 8 {
        (x * k + 8) / 15
    } else {
        x - (x * (15 - k) + 8) / 15
    }
}

/// The DXT2/3 blend: `src` over `dst`
/// by `src`'s alpha; an opaque `src` replaces, a clear one leaves `dst`;
/// otherwise per texel the weighted colours (saturating), the larger alpha,
/// and the DXT compress (`DXT3`).
fn blend_block(dst: &mut [u8], src: &[u8]) {
    let word =
        |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap_or_default());
    let half = |b: &[u8], at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
    let (sa, da) = (
        u64::from(word(src, 0)) | u64::from(word(src, 4)) << 32,
        u64::from(word(dst, 0)) | u64::from(word(dst, 4)) << 32,
    );
    if sa == u64::MAX {
        dst.copy_from_slice(src);
        return;
    }
    if sa == 0 {
        return;
    }
    let (sp, dp) = (
        palette(half(src, 8), half(src, 10)),
        palette(half(dst, 8), half(dst, 10)),
    );
    let (si, di) = (word(src, 12), word(dst, 12));
    let mut texels = [0u32; 16];
    for (k, texel) in texels.iter_mut().enumerate() {
        let (a_s, a_d) = (
            ((sa >> (4 * k)) & 0xF) as u32,
            ((da >> (4 * k)) & 0xF) as u32,
        );
        let (sc, dc) = (
            sp[((si >> (2 * k)) & 3) as usize],
            dp[((di >> (2 * k)) & 3) as usize],
        );
        let mut v = (a_s.max(a_d) * 0x11) << 24;
        for c in 0..3 {
            v |= (weigh(a_s, sc[c]) + weigh(a_s ^ 0xF, dc[c])).min(255) << (8 * c);
        }
        *texel = v;
    }
    dst.copy_from_slice(&compress_block(texels, AlphaEnc::Explicit, AlphaMod::None).to_le_bytes());
}

/// The lo-res data conversion at one level: the grid's blocks stored
/// tile by tile, each tile row-major.
fn by_tile(level: usize, grid: &[u8]) -> Vec<u8> {
    let t = 8 >> level;
    let dw = 4 * t;
    let mut out = Vec::with_capacity(grid.len());
    for tile in 0..16 {
        let (row, col) = (tile / 4, tile % 4);
        for yy in 0..t {
            for xx in 0..t {
                let at = ((row * t + yy) * dw + col * t + xx) * BLOCK;
                out.extend_from_slice(&grid[at..at + BLOCK]);
            }
        }
    }
    out
}

/// The client's DDS writer for a `DXT3` image with mips: the 128-byte header,
/// then the levels.
fn dds(width: u32, height: u32, levels: &[Vec<u8>]) -> Vec<u8> {
    const DDSD: u32 = 0x1007 | 0x8_0000 | 0x2_0000;
    const CAPS: u32 = 0x1000 | 0x40_0008;
    let mut head = [0u32; 32];
    head[0] = u32::from_le_bytes(*b"DDS ");
    head[1] = 0x7C;
    head[2] = DDSD;
    head[3] = height;
    head[4] = width;
    head[5] = u32::try_from(levels.first().map_or(0, Vec::len)).unwrap_or(0);
    head[7] = u32::try_from(levels.len()).unwrap_or(0);
    head[19] = 0x20;
    head[20] = 4;
    head[21] = u32::from_le_bytes(*b"DXT3");
    head[27] = CAPS;
    let mut out: Vec<u8> = head.iter().flat_map(|w| w.to_le_bytes()).collect();
    for level in levels {
        out.extend_from_slice(level);
    }
    out
}

/// The client's colour chunk: texel 0 of the 1×1 level's colour half (always the
/// four-colour palette), back to `R5G6B5` with the client's rounding.
fn colour_565(block: &[u8]) -> u16 {
    let half = |at: usize| u16::from_le_bytes([block[at], block[at + 1]]);
    let expand = |c: u16| {
        let (r, g, b) = (
            u32::from(c >> 11),
            u32::from((c >> 5) & 0x3F),
            u32::from(c & 0x1F),
        );
        [b << 3 | b >> 2, g << 2 | g >> 4, r << 3 | r >> 2]
    };
    let (a, b) = (expand(half(8)), expand(half(10)));
    let c = match block[12] & 3 {
        0 => a,
        1 => b,
        2 => [0, 1, 2].map(|i| (2 * a[i] + b[i] + 1) / 3),
        _ => [0, 1, 2].map(|i| (a[i] + 2 * b[i] + 1) / 3),
    };
    let five = |v: u32| (v - (v >> 5) + 4) >> 3;
    let six = |v: u32| (v - (v >> 6) + 2) >> 2;
    u16::try_from(five(c[2]) << 11 | six(c[1]) << 5 | five(c[0])).unwrap_or(0)
}

#[cfg(test)]
mod tests;
