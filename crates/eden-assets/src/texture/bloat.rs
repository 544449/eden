//! The download-time texture bloat, the ATEX bloat:
//! a served ATEX (one level, or more
//! for DXTN) to the file the client stores — the provided levels kept, the
//! rest of the chain scaled (the image scale) and re-encoded
//! ([`compress_block`]), all levels packed by
//! [`encode_atex`].
//!
//! # Rounding
//!
//! The float-to-unsigned rounds half away from zero, for every format. Older
//! clients rounded ties to even ([`IntensityRounding`]); an archive keeps what
//! each file's writer wrote.
//!
//! # Untrusted input
//!
//! The served file is parsed under [`DEFAULT_DIMENSION_CAP`]; the chain
//! allocates `4 · W · H` bytes of texels per level, bounded by that cap.

// Texel indices and tap positions are bounded by the dimension cap; the
// weights are the client's float arithmetic.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::many_single_char_names,
    reason = "the image scale's float coordinates and bounded texel indices; its a, c, w, x, y, h"
)]

use thiserror::Error;

use super::atex_write::encode_atex;
use super::dds::level_count;
use super::dxt_encode::{AlphaEnc, AlphaMod, compress_block};
use super::{AtexError, AtexImage, DEFAULT_DIMENSION_CAP, TextureFormat, expand_into};
use crate::map::bloat::IntensityRounding;

/// The ATEX bloat's sharpness; the terrain texture bloat passes `0.0`.
const SHARPNESS: f32 = 1.0;

/// Why a served texture did not bloat.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum TextureBloatError {
    /// Not an `ATEX` (an `ATTX` terrain tile bloats differently).
    #[error("not an ATEX texture")]
    NotAtex,
    /// The served file would not parse.
    #[error("the served texture is malformed: {0}")]
    Parse(#[from] AtexError),
    /// A provided level would not decode.
    #[error("a served level would not decode")]
    Decode,
}

/// One texel, `B | G<<8 | R<<16 | A<<24`.
type Texel = u32;

/// The (DXT alpha encoding, DXT alpha mode) pair per format.
const fn pair(format: TextureFormat) -> (AlphaEnc, AlphaMod) {
    match format {
        TextureFormat::Dxt1 => (AlphaEnc::Dxt1, AlphaMod::None),
        TextureFormat::Dxt2 => (AlphaEnc::Explicit, AlphaMod::Premultiply),
        TextureFormat::Dxt3 => (AlphaEnc::Explicit, AlphaMod::None),
        TextureFormat::Dxt4 => (AlphaEnc::Interpolated, AlphaMod::Premultiply),
        TextureFormat::Dxt5 | TextureFormat::Dxtn => (AlphaEnc::Interpolated, AlphaMod::None),
        TextureFormat::Dxta => (AlphaEnc::Interpolated, AlphaMod::AlphaOnly),
        TextureFormat::Dxtl => (AlphaEnc::Interpolated, AlphaMod::Luminance),
    }
}

/// A level's blocks decoded to texels (the image blit to ARGB8).
fn texels(format: TextureFormat, (w, h): (u32, u32), blocks: &[u8]) -> Option<Vec<Texel>> {
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    expand_into(format, w, h, blocks, &mut rgba).ok()?;
    Some(
        rgba.as_chunks::<4>()
            .0
            .iter()
            .map(|&[r, g, b, a]| u32::from_le_bytes([b, g, r, a]))
            .collect(),
    )
}

/// The Keys weights at fraction `t`, sharpness `p`, taps `i−1 .. i+2`.
fn weights(t: f64, p: f64) -> [f64; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [
        -p * t - p * t3 + 2.0 * p * t2,
        (2.0 - p) * t3 + (p - 3.0) * t2 + 1.0,
        p * t + (p - 2.0) * t3 + (3.0 - 2.0 * p) * t2,
        p * t3 - p * t2,
    ]
}

/// One axis: per destination index, the four wrapped source taps and their
/// weights (for a power-of-two 2:1 axis this is the fast path).
fn axis(src: u32, dst: u32, p: f32) -> Vec<([usize; 4], [f64; 4])> {
    (0..dst)
        .map(|d| {
            let s = ((d as f32 + 0.5) * src as f32) / dst as f32 - 0.5;
            let i = s.floor();
            let t = s - i;
            let i = i as i64;
            let taps = [-1_i64, 0, 1, 2].map(|k| ((i + k) as u32 % src) as usize);
            (taps, weights(f64::from(t), f64::from(p)))
        })
        .collect()
}

/// The float-to-unsigned after the clamp.
fn to_byte(v: f32, rounding: IntensityRounding) -> u32 {
    let v = v.clamp(0.0, 255.0);
    match rounding {
        IntensityRounding::HalfAway => v.round() as u32,
        IntensityRounding::HalfEven => v.round_ties_even() as u32,
    }
}

/// The image scale: the fast path for an exact 2:1 reduction of a power-of-two
/// source, else the general path ([`scale_general`]).
fn scale(
    src: &[Texel],
    s: (u32, u32),
    d: (u32, u32),
    p: f32,
    rounding: IntensityRounding,
) -> Vec<Texel> {
    let fast = d.0 * 2 == s.0 && d.1 * 2 == s.1 && s.0.is_power_of_two() && s.1.is_power_of_two();
    if fast {
        scale_fast(src, s, d, p, rounding)
    } else {
        scale_general(src, s, d, p, rounding)
    }
}

/// The fast path: alpha-weighted colour unless the alpha lands
/// on 0 or 255. Every sum is exact; the one division is `f32`.
fn scale_fast(
    src: &[Texel],
    (sw, sh): (u32, u32),
    (dw, dh): (u32, u32),
    p: f32,
    rounding: IntensityRounding,
) -> Vec<Texel> {
    let to_byte = |v| to_byte(v, rounding);
    let (xs, ys) = (axis(sw, dw, p), axis(sh, dh, p));
    let mut out = Vec::with_capacity((dw * dh) as usize);
    for (ty, wy) in &ys {
        for (tx, wx) in &xs {
            let (mut a, mut c, mut ca) = (0.0_f64, [0.0_f64; 3], [0.0_f64; 3]);
            for (&sy, &fy) in ty.iter().zip(wy) {
                for (&sx, &fx) in tx.iter().zip(wx) {
                    let w = fy * fx;
                    let [b, g, r, al] = src
                        .get(sy * sw as usize + sx)
                        .copied()
                        .unwrap_or(0)
                        .to_le_bytes();
                    let al = f64::from(al);
                    a += w * al;
                    for ((sum, sum_a), v) in c.iter_mut().zip(ca.iter_mut()).zip([b, g, r]) {
                        *sum += w * f64::from(v);
                        *sum_a += w * f64::from(v) * al;
                    }
                }
            }
            let af = (a as f32).clamp(0.0, 255.0);
            let alpha = to_byte(af);
            let ch = |j: usize| {
                let (sum, sum_a) = (
                    c.get(j).copied().unwrap_or(0.0),
                    ca.get(j).copied().unwrap_or(0.0),
                );
                if alpha == 0 || alpha == 255 {
                    to_byte(sum as f32)
                } else {
                    to_byte(sum_a as f32 / af)
                }
            };
            out.push(ch(0) | ch(1) << 8 | ch(2) << 16 | alpha << 24);
        }
    }
    out
}

/// An `f64` stored as `f32`.
const fn st(v: f64) -> f32 {
    v as f32
}

/// The general path's coordinate: `s =
/// f32(((d + 0.5)·S)·inv − 0.5)` in `f64`, `inv = f32(1/D)`, then
/// The float-to-int floor and `t = f32(s − i)`.
fn coordinate(d: u32, src: u32, inv: f32) -> (i64, f32) {
    let s = st((f64::from(d as f32) + 0.5) * f64::from(src as f32) * f64::from(inv) - 0.5);
    let i = s.floor() as i32;
    (i64::from(i), st(f64::from(s) - f64::from(i as f32)))
}

/// The general path's four weights at `t`, for the taps `+2, +1, 0, −1` in
/// that order. Computed in `f64`, each stored `f32`.
fn lane_weights(t: f32, p: f32) -> [f32; 4] {
    let p = f64::from(p);
    let t = f64::from(t);
    let (k68, k70, k78, k80) = (2.0 - p, p - 3.0, p - 2.0, 3.0 - 2.0 * p);
    let pt = p * t;
    let pt2 = pt * t;
    let pt3 = pt2 * t;
    let wm1 = st((2.0 * p * t * t - pt3) - pt);
    let w0 = st((k68 * t * t * t + k70 * t * t) + 1.0);
    let w1 = st(pt + (k78 * t * t * t + k80 * t * t));
    let w2 = st(pt3 - pt2);
    [w2, w1, w0, wm1]
}

/// The four wrapped taps in the weights' order, `(u32)(i + k) % dim`.
fn lane_taps(i: i64, dim: u32) -> [usize; 4] {
    [2_i64, 1, 0, -1].map(|k| ((i + k) as u32 % dim) as usize)
}

/// One channel's sum: per column, rows `−1, 0, +1, +2` accumulated in `f32`,
/// then the columns added in pairs.
fn lane_sum(term: impl Fn(usize, usize) -> f32) -> f32 {
    let mut acc = [0.0_f32; 4];
    for (n, row) in [3, 2, 1, 0].into_iter().enumerate() {
        for (lane, a) in acc.iter_mut().enumerate() {
            let v = term(row, lane);
            *a = if n == 0 { v } else { *a + v };
        }
    }
    (acc[0] + acc[1]) + (acc[2] + acc[3])
}

/// The image scale, general path: weights from the coordinate above, the 2-D
/// weight `f32(wx·wy)`, sums in `f32`, the alpha clamped to `[0, 255]`; the
/// premultiplied colour `f32(c·a)·w` divided by the clamped alpha in `f64`.
#[allow(
    clippy::indexing_slicing,
    reason = "lane and row indices are 0..4 into [_; 4]"
)]
fn scale_general(
    src: &[Texel],
    (sw, sh): (u32, u32),
    (dw, dh): (u32, u32),
    p: f32,
    rounding: IntensityRounding,
) -> Vec<Texel> {
    let to_byte = |v| to_byte(v, rounding);
    let inv = |d: u32| st(1.0 / f64::from(d as f32));
    let (inv_w, inv_h) = (inv(dw), inv(dh));
    let byte = |x: usize, y: usize, ch: usize| -> f32 {
        let texel = src.get(y * sw as usize + x).copied().unwrap_or(0);
        f32::from(texel.to_le_bytes()[ch])
    };
    let clamp = |v: f32| {
        let v = if 255.0 < v { 255.0 } else { v };
        if 0.0 < v || v == 0.0 { v } else { 0.0 }
    };
    let mut out = Vec::with_capacity((dw * dh) as usize);
    for y in 0..dh {
        let (iy, ty) = coordinate(y, sh, inv_h);
        let (rows, wy) = (lane_taps(iy, sh), lane_weights(ty, p));
        for x in 0..dw {
            let (ix, tx) = coordinate(x, sw, inv_w);
            let (cols, wx) = (lane_taps(ix, sw), lane_weights(tx, p));
            // `W[row][col] = f32(wx[col] · wy[row])`.
            let w2d: [[f32; 4]; 4] = wy.map(|r| wx.map(|c| c * r));
            let a = clamp(lane_sum(|r, l| byte(cols[l], rows[r], 3) * w2d[r][l]));
            let alpha = to_byte(a);
            let ch = |j: usize| {
                if alpha == 0 || alpha == 255 {
                    to_byte(clamp(lane_sum(|r, l| {
                        byte(cols[l], rows[r], j) * w2d[r][l]
                    })))
                } else {
                    let sum = lane_sum(|r, l| {
                        (byte(cols[l], rows[r], j) * byte(cols[l], rows[r], 3)) * w2d[r][l]
                    });
                    to_byte(clamp(st(f64::from(sum) / f64::from(a))))
                }
            };
            out.push(ch(0) | ch(1) << 8 | ch(2) << 16 | alpha << 24);
        }
    }
    out
}

/// The DXT encoder blit: the gather per 4×4 block (a missing column
/// repeats the pixel before it, a missing row the last value written), the
/// DXTN swizzle, the DXT compress; blocks row-major.
fn encode(format: TextureFormat, (w, h): (u32, u32), px: &[Texel]) -> Vec<u8> {
    let (enc, alpha_mod) = pair(format);
    let mut out = Vec::new();
    for by in 0..h.div_ceil(4) {
        for bx in 0..w.div_ceil(4) {
            let mut block = [0u32; 16];
            let mut last = 0;
            for (slot, (r, c)) in block
                .iter_mut()
                .zip((0..4).flat_map(|r| (0..4).map(move |c| (r, c))))
            {
                let (y, x) = (by * 4 + r, bx * 4 + c);
                let v = if y < h && x < w {
                    px.get((y * w + x) as usize).copied().unwrap_or(0)
                } else {
                    last
                };
                *slot = v;
                last = v;
            }
            if format == TextureFormat::Dxtn {
                for t in &mut block {
                    let red = (*t >> 16) & 0xFF;
                    *t = (*t & 0xFFFF) | red << 24 | 0x80 << 16;
                }
            }
            let b = compress_block(block, enc, alpha_mod);
            out.extend_from_slice(b.to_le_bytes().get(..b.byte_len()).unwrap_or(&[]));
        }
    }
    out
}

/// Level `n`'s dimensions, floored at 1.
fn dims((w, h): (u16, u16), n: usize) -> (u32, u32) {
    let shift = |v: u16| u32::from(v).checked_shr(n as u32).unwrap_or(0).max(1);
    (shift(w), shift(h))
}

/// The whole chain's blocks: `provided` kept, levels `provided.len()..`
/// The level count calculation scaled from the last provided level at
/// sharpness `p` and encoded. `None` when a provided level does not decode.
pub(super) fn mip_chain(
    format: TextureFormat,
    size: (u16, u16),
    provided: &[Vec<u8>],
    p: f32,
    rounding: IntensityRounding,
) -> Option<Vec<Vec<u8>>> {
    let count = level_count(u32::from(size.0), u32::from(size.1)) as usize;
    let mut levels = provided.to_vec();
    let start = provided.len();
    let last = start.checked_sub(1)?;
    if start >= count {
        return Some(levels);
    }
    let mut px = texels(format, dims(size, last), provided.get(last)?)?;
    for n in start..count {
        px = scale(&px, dims(size, n - 1), dims(size, n), p, rounding);
        levels.push(encode(format, dims(size, n), &px));
    }
    Some(levels)
}

/// The ATEX bloat: the served `ATEX` to the file the client stores.
///
/// # Errors
///
/// [`TextureBloatError::NotAtex`] for an `ATTX` or anything else,
/// [`TextureBloatError::Parse`] / [`TextureBloatError::Decode`] for a
/// malformed served file.
pub fn bloat_atex(served: &[u8]) -> Result<Vec<u8>, TextureBloatError> {
    bloat_atex_as(served, IntensityRounding::default())
}

/// [`bloat_atex`] as a client rounding as `rounding` writes it.
///
/// # Errors
///
/// As [`bloat_atex`].
pub fn bloat_atex_as(
    served: &[u8],
    rounding: IntensityRounding,
) -> Result<Vec<u8>, TextureBloatError> {
    if !served.starts_with(&super::ATEX_MAGIC) {
        return Err(TextureBloatError::NotAtex);
    }
    let image = AtexImage::parse(served, DEFAULT_DIMENSION_CAP)?;
    let desc = image.desc();
    let mut provided = Vec::new();
    for level in 0..desc.levels {
        let len =
            usize::try_from(desc.level_bytes(level)).map_err(|_| TextureBloatError::Decode)?;
        let mut dst = vec![0u8; len];
        image.decode_level_into(level, &mut dst)?;
        provided.push(dst);
    }
    let size = (desc.width, desc.height);
    let levels = mip_chain(desc.format, size, &provided, SHARPNESS, rounding)
        .ok_or(TextureBloatError::Decode)?;
    let refs: Vec<&[u8]> = levels.iter().map(Vec::as_slice).collect();
    Ok(encode_atex(desc.format, desc.width, desc.height, &refs))
}
