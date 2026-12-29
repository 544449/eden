//! The client's DXT block encoder, the DXT compress: 16 texels in, one
//! DXT1/2/3/4/5/A/L block out, byte for byte what the client writes.
//!
//! Every blit that cannot copy blocks re-encodes through this function,
//! and gMod hashes the bytes the
//! client uploads (`texmod::hash`), so a composite atlas can only match a
//! pack entry if this encoder matches the client's exactly. The algorithm is
//! the client's, one quirk included (the colour range scan, below).
//!
//! # The shape
//!
//! 1. **Alpha pre-pass** ([`AlphaMod::Luminance`]: `A = max(B, G, R)`).
//! 2. **Alpha half** ([`AlphaEnc::Explicit`]: 4-bit nibbles;
//!    [`AlphaEnc::Interpolated`]: the 8-value / 6-value choice).
//! 3. **Stop** for [`AlphaMod::AlphaOnly`] (`DXTA`).
//! 4. **Decode the alpha half back** into the texels, then premultiply
//!    ([`AlphaMod::Premultiply`]) or un-premultiply ([`AlphaMod::Luminance`]).
//! 5. **Colour half**: the included texels (`u32 >= 0x8000_0000` for DXT1,
//!    all otherwise), a solid block when none are included, else a line fit
//!    in a scaled `Y, U, V` space, then an endpoint search that nudges one
//!    5/6-bit field at a time while the summed error drops.
//!
//! # The colour range scan is not masked (a client quirk, kept)
//!
//! The scan for the per-component minimum and maximum starts at the first
//! included texel and then takes **every later texel**, included or not. The
//! regression itself is masked. Only DXT1 blocks with transparent texels see the
//! difference; four of the fixtures are such blocks and fail without the quirk.
//!
//! # Precision
//!
//! The line fit is `f64` arithmetic.
//!
//! The encoder's tables: the 8→5 / 8→6 quantisers, the 5→8 / 6→8 expanders, the search steps and
//! masks, the alpha code maps, the nibble table, and the clamp `4294967295.0`.

// Every arithmetic expression below is over a channel (0..=255), a scaled
// luma/chroma value (below 2^25), a texel index (0..16) or an endpoint
// (0..=0xffff); the bounds are stated where a sum could approach `u32`.
// Indexing is into fixed arrays: `[_; 16]` by a texel loop counter, `[_; 4]`
// by a palette index below 4, `[_; 8]` by an alpha code of at most 7, and `[_;
// 32]` / `[_; 64]` by a masked 5- or 6-bit field. Nothing here indexes by an
// offset read from input.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    clippy::indexing_slicing
)]

/// Texels in one block.
pub const BLOCK_TEXELS: usize = 16;

/// The DXT alpha encoding: what the block's alpha half is.
///
/// The discriminants are the client's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AlphaEnc {
    /// `DXT1`: no alpha half; a texel with `A < 0x80` becomes index 3
    /// (transparent) in a 3-colour block.
    Dxt1 = 1,
    /// `DXT2`/`DXT3`: sixteen 4-bit alphas.
    Explicit = 2,
    /// `DXT4`/`DXT5`/`DXTA`/`DXTL`/`DXTN`: two endpoints and 3-bit codes.
    Interpolated = 3,
}

/// The DXT alpha mode: what happens to colour and alpha around the alpha half.
///
/// The discriminants are the client's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AlphaMod {
    /// Colour and alpha independent (`DXT1`, `DXT3`, `DXT5`, `DXTN`).
    None = 0,
    /// Colour multiplied by the quantised alpha (`DXT2`, `DXT4`).
    Premultiply = 1,
    /// `A := max(B, G, R)`, then colour divided by the quantised `A` (`DXTL`).
    Luminance = 2,
    /// The alpha half only, no colour half (`DXTA`).
    AlphaOnly = 3,
}

/// One encoded block: the words the client writes, in order.
///
/// Two words for `DXT1` and `DXTA`, four for the others (alpha half first),
/// none for the degenerate `DXT1` + [`AlphaMod::AlphaOnly`] pair.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct EncodedBlock {
    words: [u32; 4],
    len: usize,
}

impl EncodedBlock {
    /// The words written, little-endian when stored.
    pub fn words(&self) -> &[u32] {
        self.words.get(..self.len).unwrap_or(&[])
    }

    /// The block's bytes: the first [`Self::byte_len`] are meaningful, the
    /// rest are zero.
    pub fn to_le_bytes(&self) -> [u8; 16] {
        let mut out = [0u8; 16];
        for (chunk, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(self.words()) {
            *chunk = word.to_le_bytes();
        }
        out
    }

    /// Bytes in the block: 4 per word.
    pub fn byte_len(&self) -> usize {
        self.len * 4
    }
}

/// The DXT compress: encodes 16 texels (`B | G<<8 | R<<16 | A<<24`, row
/// major) as one block.
///
/// The format pairs: `DXT1` is
/// `(Dxt1, None)`, `DXT2` `(Explicit, Premultiply)`, `DXT3`
/// `(Explicit, None)`, `DXT4` `(Interpolated, Premultiply)`, `DXT5` and
/// `DXTN` `(Interpolated, None)`, `DXTA` `(Interpolated, AlphaOnly)`, `DXTL`
/// `(Interpolated, Luminance)`.
pub fn compress_block(
    texels: [u32; BLOCK_TEXELS],
    enc: AlphaEnc,
    alpha_mod: AlphaMod,
) -> EncodedBlock {
    let mut texels = texels;
    if alpha_mod == AlphaMod::Luminance {
        for t in &mut texels {
            let [b, g, r, _] = t.to_le_bytes();
            *t = (*t & 0x00ff_ffff) | u32::from(b.max(g).max(r)) << 24;
        }
    }
    let mut block = EncodedBlock {
        words: [0; 4],
        len: 0,
    };
    let alpha = match enc {
        AlphaEnc::Dxt1 => None,
        AlphaEnc::Explicit => Some(encode_alpha_explicit(&texels)),
        AlphaEnc::Interpolated => Some(encode_alpha_interpolated(&texels)),
    };
    if let Some([w0, w1]) = alpha {
        block.words[0] = w0;
        block.words[1] = w1;
        block.len = 2;
    }
    if alpha_mod == AlphaMod::AlphaOnly {
        return block;
    }
    if alpha_mod != AlphaMod::None {
        match (enc, alpha) {
            (AlphaEnc::Explicit, Some(words)) => decode_alpha_explicit(&mut texels, words),
            (AlphaEnc::Interpolated, Some(words)) => decode_alpha_interpolated(&mut texels, words),
            _ => {}
        }
        if alpha_mod == AlphaMod::Premultiply {
            premultiply(&mut texels);
        } else {
            unpremultiply(&mut texels);
        }
    }
    let threshold = if enc == AlphaEnc::Dxt1 {
        0x8000_0000
    } else {
        0
    };
    let [w0, w1] = encode_colour(&texels, threshold);
    block.words[block.len] = w0;
    block.words[block.len + 1] = w1;
    block.len += 2;
    block
}

/// The explicit alpha encoder: sixteen nibbles `(a·15 + 0x80) / 255`, texel 0 in the
/// lowest nibble of word 0.
pub fn encode_alpha_explicit(texels: &[u32; BLOCK_TEXELS]) -> [u32; 2] {
    let mut words = [0u32; 2];
    for (i, t) in texels.iter().enumerate() {
        let nibble = ((t >> 24) * 15 + 0x80) / 0xff;
        words[i / 8] |= nibble << (4 * (i % 8));
    }
    words
}

/// The 8-value mode's code for `q = 0..=7` steps from the minimum.
const CODE_8: [u64; 8] = [1, 7, 6, 5, 4, 3, 2, 0];
/// The 6-value mode's code for `q = 0..=5` steps from the low endpoint
/// (the client's map; codes 6 and 7 are the literal `0` and `255`).
const CODE_6: [u64; 6] = [0, 2, 3, 4, 5, 1];

/// The interpolated alpha encoder: the interpolated alpha half.
pub fn encode_alpha_interpolated(texels: &[u32; BLOCK_TEXELS]) -> [u32; 2] {
    // The client's scan: `min` over all, `min_nz` over a != 0, `max_n255`
    // over a != 255, `max` over all (255 wins once seen).
    let mut min = 0xffu32;
    let mut min_nz = 0xffu32;
    let mut max_n255 = 0u32;
    let mut max = 0u32;
    for t in texels {
        let a = t >> 24;
        if a < min_nz {
            if a == 0 {
                min = 0;
                continue;
            }
            min_nz = a;
            if min != 0 {
                min = a;
            }
        }
        if max_n255 < a {
            if a == 0xff {
                max = a;
            } else {
                max_n255 = a;
                if max != 0xff {
                    max = a;
                }
            }
        }
    }
    let mut codes = 0u64;
    let (a0, a1);
    if min_nz < max_n255 && (max - min) * 5 <= (max_n255 - min_nz) * 7 {
        // 8-value mode; `max > min` here, so `range` is not zero.
        let range = max - min;
        for (i, t) in texels.iter().enumerate() {
            let q = ((t >> 24) + range / 14 - min) * 7 / range;
            codes |= CODE_8[q.min(7) as usize] << (3 * i);
        }
        (a0, a1) = (max, min);
    } else {
        let lo = min_nz.min(0xfe);
        let hi = max_n255.max(lo + 1);
        let range = hi - lo;
        for (i, t) in texels.iter().enumerate() {
            let a = t >> 24;
            let code = match a {
                0 => 6,
                0xff => 7,
                _ => CODE_6[(((a + range / 10 - lo) * 5) / range).min(5) as usize],
            };
            codes |= code << (3 * i);
        }
        (a0, a1) = (lo, hi);
    }
    let bits = u64::from(a0) | u64::from(a1) << 8 | codes << 16;
    #[allow(
        clippy::cast_possible_truncation,
        reason = "splitting a 64-bit field into its two words"
    )]
    [bits as u32, (bits >> 32) as u32]
}

/// The explicit alpha decoder: writes the explicit alpha half back into the texels.
fn decode_alpha_explicit(texels: &mut [u32; BLOCK_TEXELS], words: [u32; 2]) {
    for (i, t) in texels.iter_mut().enumerate() {
        let nibble = (words[i / 8] >> (4 * (i % 8))) & 0xf;
        *t = (*t & 0x00ff_ffff) | (nibble * 0x11) << 24;
    }
}

/// The interpolated alpha decoder: writes the interpolated alpha half back into the texels.
fn decode_alpha_interpolated(texels: &mut [u32; BLOCK_TEXELS], words: [u32; 2]) {
    let palette = alpha_palette(words[0] & 0xff, (words[0] >> 8) & 0xff);
    let codes = u64::from(words[0] >> 16) | u64::from(words[1]) << 16;
    for (i, t) in texels.iter_mut().enumerate() {
        let code = (codes >> (3 * i)) & 7;
        #[allow(clippy::cast_possible_truncation, reason = "masked to 3 bits")]
        let a = palette[code as usize];
        *t = (*t & 0x00ff_ffff) | a << 24;
    }
}

/// The eight alphas of an interpolated alpha half with endpoints `a0`, `a1`
/// (`0..=255`): `a1 < a0` is the 8-value mode
/// (`((7−k)·a0 + k·a1 + 3) / 7`), else the 6-value mode (`/ 5` with `+2`,
/// entries 6 and 7 the literal 0 and 255). The same arithmetic in
/// the interpolated alpha decoder and in every blend that decodes an alpha half.
pub fn alpha_palette(a0: u32, a1: u32) -> [u32; 8] {
    let mut palette = [a0, a1, 0, 0, 0, 0, 0, 0xff];
    if a1 < a0 {
        for (k, p) in (1..7u32).zip(palette.iter_mut().skip(2)) {
            *p = ((7 - k) * a0 + k * a1 + 3) / 7;
        }
    } else {
        for (k, p) in (1..5u32).zip(palette.iter_mut().skip(2)) {
            *p = ((5 - k) * a0 + k * a1 + 2) / 5;
        }
    }
    palette
}

/// `mod == 1`: each channel `(c·A + 0x80) / 255`.
fn premultiply(texels: &mut [u32; BLOCK_TEXELS]) {
    for t in texels {
        let a = *t >> 24;
        let ch = |s: u32| ((((*t >> s) & 0xff) * a + 0x80) / 0xff) << s;
        *t = a << 24 | ch(16) | ch(8) | ch(0);
    }
}

/// `mod == 2`: each channel `min(255, (c·255 + A/2) / A)`; `A == 0` clears
/// the texel.
fn unpremultiply(texels: &mut [u32; BLOCK_TEXELS]) {
    for t in texels {
        let a = *t >> 24;
        if a == 0 {
            *t = 0;
            continue;
        }
        let ch = |s: u32| ((((*t >> s) & 0xff) * 0xff + (a >> 1)) / a).min(0xff) << s;
        *t = a << 24 | ch(16) | ch(8) | ch(0);
    }
}

/// The client's 8→5 quantiser: the nearest 5-bit code, biased at a few ties.
/// `c` is `0..=255`.
pub const fn q5(c: u32) -> u32 {
    (c * 19 + 99) / 157
}

/// The client's 8→6 quantiser. `c` is `0..=255`.
pub const fn q6(c: u32) -> u32 {
    (c * 47 + 143) / 191
}

/// 5→8 by bit replication (the client's table). `v` is `0..=31`.
pub const fn expand5(v: u32) -> u32 {
    (v << 3) | (v >> 2)
}

/// 6→8 by bit replication (the client's table). `v` is `0..=63`.
pub const fn expand6(v: u32) -> u32 {
    (v << 2) | (v >> 4)
}

/// The scaled luma/chroma triple. The weights each sum to `0x10101`, so
/// every component is in `0..=0xffffff`; the offset is added before the
/// subtractions so no intermediate goes negative.
fn yuv(texel: u32) -> [u32; 3] {
    let b = texel & 0xff;
    let g = (texel >> 8) & 0xff;
    let r = (texel >> 16) & 0xff;
    [
        r * 0x36a8 + g * 0xb7cd + b * 0x128c,
        b * 0x8081 + 0x7f_ff80 - r * 0x1d74 - g * 0x630c,
        r * 0x8081 + 0x7f_ff80 - b * 0x0bc7 - g * 0x74b9,
    ]
}

/// The client's colour half: `[e0 | e1 << 16, indices]`.
fn encode_colour(texels: &[u32; BLOCK_TEXELS], threshold: u32) -> [u32; 2] {
    let mut mask = 0u32;
    let mut first = BLOCK_TEXELS;
    for (i, t) in texels.iter().enumerate() {
        if *t >= threshold {
            mask |= 1 << i;
            first = first.min(i);
        }
    }
    let n = mask.count_ones();
    if n == 0 {
        // Solid block from texel 0, 3-colour, every texel index 3.
        let t = texels[0];
        let c = q5((t >> 16) & 0xff) << 11 | q6((t >> 8) & 0xff) << 5 | q5(t & 0xff);
        let (e0, e1) = if c == 0 { (0, 1) } else { (c - 1, c) };
        return [e0 | e1 << 16, u32::MAX];
    }
    let ys = texels.map(yuv);
    // The client quirk: from the first included texel on, every texel.
    let mut lo = ys[first];
    let mut hi = ys[first];
    for y in ys.iter().skip(first + 1) {
        for k in 0..3 {
            lo[k] = lo[k].min(y[k]);
            hi[k] = hi[k].max(y[k]);
        }
    }
    let transparent = n < 16;
    let (e0, e1) = line_fit(mask, n, &ys, lo, hi, transparent);
    refine(texels, &ys, mask, n, (e0, e1), transparent)
}

/// The client's line fit: the principal axis, the two regressions, the endpoints.
fn line_fit(
    mask: u32,
    n: u32,
    ys: &[[u32; 3]; BLOCK_TEXELS],
    lo: [u32; 3],
    hi: [u32; 3],
    transparent: bool,
) -> (u32, u32) {
    let d = [2 * (hi[0] - lo[0]), hi[1] - lo[1], hi[2] - lo[2]];
    let mut axis = usize::from(d[0] < d[1]);
    if d[2] > d[0].max(d[1]) {
        axis = 2;
    }
    let mut end0 = [0u32; 3];
    let mut end1 = [0u32; 3];
    end0[axis] = lo[axis];
    end1[axis] = hi[axis];
    for other in (0..3).filter(|&k| k != axis) {
        let (slope, intercept) = regress(mask, n, ys, axis, other);
        end0[other] = clamp_to_u32(f64::from(lo[axis]) * slope + intercept);
        end1[other] = clamp_to_u32(f64::from(hi[axis]) * slope + intercept);
    }
    let [b0, g0, r0] = to_rgb(end0);
    let [b1, g1, r1] = to_rgb(end1);
    let mut e0 = (r0 * 31 / 255) << 11 | (g0 * 63 / 255) << 5 | (b0 * 31 / 255);
    // The client's `(x·k + 254) / 255`.
    let mut e1 =
        (r1 * 31).div_ceil(255) << 11 | (g1 * 63).div_ceil(255) << 5 | (b1 * 31).div_ceil(255);
    if e0 == e1 {
        if e1 & 0x1f == 0x1f {
            e0 -= 1;
        } else {
            e1 += 1;
        }
    }
    if (e0 < e1) == transparent {
        (e0, e1)
    } else {
        (e1, e0)
    }
}

/// The client's regression: least squares of component `other` on `axis` over the
/// included texels, in `f64`; `(slope, intercept)`.
fn regress(
    mask: u32,
    n: u32,
    ys: &[[u32; 3]; BLOCK_TEXELS],
    axis: usize,
    other: usize,
) -> (f64, f64) {
    let included = || {
        ys.iter()
            .enumerate()
            .filter(move |(i, _)| mask & (1 << i) != 0)
            .map(|(_, y)| (f64::from(y[axis]), f64::from(y[other])))
    };
    let count = f64::from(n);
    let (mut sx, mut sy) = (0.0f64, 0.0f64);
    for (x, y) in included() {
        sx += x;
        sy += y;
    }
    let (mut sxx, mut sxy) = (0.0f64, 0.0f64);
    for (x, y) in included() {
        let dx = x - sx / count;
        sxx += dx * dx;
        sxy += dx * y;
    }
    if sxx >= 1.0 {
        let slope = sxy / sxx;
        if slope.abs() <= 100.0 {
            return (slope, (sy - slope * sx) / count);
        }
    }
    (0.0, sy / count)
}

/// Clamps to `[0, 4294967295.0]` (a NaN becomes 0), then truncates.
fn clamp_to_u32(v: f64) -> u32 {
    let v = if v > 4_294_967_295.0 {
        4_294_967_295.0
    } else {
        v
    };
    let v = if v >= 0.0 { v } else { 0.0 };
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=u32::MAX just above; `as` truncates toward zero, as the client does"
    )]
    let out = v as u32;
    out
}

/// The client's back-conversion: `Y, U, V` back to `[B, G, R]`, 64-bit, each clamped to
/// `0..=255`.
#[allow(
    clippy::many_single_char_names,
    reason = "the client's Y, U, V and B, G, R"
)]
fn to_rgb([y, u, v]: [u32; 3]) -> [u32; 3] {
    let y = i64::from(y) << 16;
    let (u, v) = (i64::from(u), i64::from(v));
    let r = (y + v * 0x1_931d - 0xc9_8e60_0000) >> 32;
    let g = (y - u * 0x2ff0 - v * 0x77e0 + 0x53_e840_0000) >> 32;
    let b = (y + u * 0x1_db0d - 0xed_8650_0000) >> 32;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255 before the cast"
    )]
    let clamp = |c: i64| c.clamp(0, 255) as u32;
    [clamp(b), clamp(g), clamp(r)]
}

/// The client's palette: the 8-bit palette (`0x00RRGGBB`, alpha 0) of an endpoint
/// pair. `e1 < e0` is 4-colour; otherwise entry 2 is the rounded-up mean and
/// entry 3 repeats it (no black). Every blend builds its palettes with this
/// arithmetic; the alphas they OR in are their own.
pub fn palette(e0: u32, e1: u32) -> [u32; 4] {
    let expand = |c: u32| {
        [
            expand5(c & 0x1f),
            expand6((c >> 5) & 0x3f),
            expand5((c >> 11) & 0x1f),
        ]
    };
    let (p0, p1) = (expand(e0), expand(e1));
    let pack = |c: [u32; 3]| c[2] << 16 | c[1] << 8 | c[0];
    let mix =
        |f: &dyn Fn(u32, u32) -> u32| pack([f(p0[0], p1[0]), f(p0[1], p1[1]), f(p0[2], p1[2])]);
    if e1 < e0 {
        let c2 = mix(&|a, b| (2 * a + b + 1) / 3);
        let c3 = mix(&|a, b| (a + 2 * b + 1) / 3);
        [pack(p0), pack(p1), c2, c3]
    } else {
        // Entry 3 repeats entry 2; a 3-colour search never reaches it.
        let c2 = mix(&|a, b| (a + b).div_ceil(2));
        [pack(p0), pack(p1), c2, c2]
    }
}

/// The endpoint search step per channel `B, G, R`, and the
/// field it moves.
const STEP: [u32; 3] = [1, 0x20, 0x800];
const FIELD: [u32; 3] = [0x1f, 0x7e0, 0xf800];

/// The colour half's search loop over the palette and the nearest-entry search.
fn refine(
    texels: &[u32; BLOCK_TEXELS],
    ys: &[[u32; 3]; BLOCK_TEXELS],
    mask: u32,
    n: u32,
    start: (u32, u32),
    transparent: bool,
) -> [u32; 2] {
    let entries = if transparent { 3 } else { 4 };
    let mut best = [start.0, start.1];
    let mut best_err = u32::MAX;
    let mut best_indices = 0u32;
    let mut residual = [0i32; 3];
    let mut candidate = best;
    let mut step = 0usize;
    loop {
        let pal = palette(candidate[0], candidate[1]);
        let pal_yuv = pal.map(yuv);
        let mut indices = 0u32;
        let mut err = 0u32;
        let mut res = [0i32; 3];
        for (i, (t, y)) in texels.iter().zip(ys).enumerate() {
            if mask & (1 << i) == 0 {
                indices |= 3 << (2 * i);
                continue;
            }
            let mut pick = 0u32;
            let mut pick_rgb = pal[0];
            let mut pick_err = u32::MAX;
            for ((j, p), rgb) in (0u32..).zip(&pal_yuv).zip(pal).take(entries) {
                let e = p[2].abs_diff(y[2]) + 2 * p[0].abs_diff(y[0]) + p[1].abs_diff(y[1]);
                if e < pick_err {
                    pick_err = e;
                    pick = j;
                    pick_rgb = rgb;
                }
            }
            err += pick_err;
            indices |= pick << (2 * i);
            // Signed sums of texel minus entry, per channel `B, G, R`.
            let (tb, pb) = (t.to_le_bytes(), pick_rgb.to_le_bytes());
            for (k, r) in res.iter_mut().enumerate() {
                *r += i32::from(tb[k]) - i32::from(pb[k]);
            }
        }
        if err < best_err {
            best = candidate;
            best_err = err;
            best_indices = indices;
            residual = res;
            if err < n << 19 {
                break;
            }
            step = step.saturating_sub(1);
        }
        let channel = step >> 1;
        let end = step & 1;
        if channel == 3 {
            break;
        }
        let delta = if residual[channel] < 1 {
            STEP[channel].wrapping_neg()
        } else {
            STEP[channel]
        };
        let field = FIELD[channel];
        candidate[end] = (best[end] & !field) | (best[end].wrapping_add(delta) & field);
        candidate[1 - end] = best[1 - end];
        if (candidate[0] < candidate[1]) != transparent {
            candidate.swap(0, 1);
        }
        step += 1;
    }
    [best[0] | best[1] << 16, best_indices]
}

#[cfg(test)]
mod fixtures;

#[cfg(test)]
mod tests {
    use super::fixtures::{CASES, Case};
    use super::*;

    fn enc_of(v: u8) -> AlphaEnc {
        match v {
            1 => AlphaEnc::Dxt1,
            2 => AlphaEnc::Explicit,
            _ => AlphaEnc::Interpolated,
        }
    }

    fn mod_of(v: u8) -> AlphaMod {
        match v {
            0 => AlphaMod::None,
            1 => AlphaMod::Premultiply,
            2 => AlphaMod::Luminance,
            _ => AlphaMod::AlphaOnly,
        }
    }

    /// Runs every fixture of one `(enc, mod)` group and names each mismatch.
    fn check(enc: u8, alpha_mod: u8) {
        let group: Vec<&Case> = CASES
            .iter()
            .filter(|c| c.enc == enc && c.alpha_mod == alpha_mod)
            .collect();
        assert!(!group.is_empty(), "no fixtures for ({enc}, {alpha_mod})");
        let bad: Vec<String> = group
            .iter()
            .filter_map(|c| {
                let got = compress_block(c.texels, enc_of(c.enc), mod_of(c.alpha_mod));
                (got.words() != c.words).then(|| {
                    format!(
                        "{}: got {:08x?}, want {:08x?}",
                        c.name,
                        got.words(),
                        c.words
                    )
                })
            })
            .collect();
        assert!(
            bad.is_empty(),
            "({enc}, {alpha_mod}) mismatches:\n{}",
            bad.join("\n")
        );
    }

    /// With `EDEN_BLESS` set, rewrites `dxt_encode/fixtures.rs`
    /// with Eden's own words for every case's texels; otherwise does nothing.
    #[test]
    fn bless_dxt_encode_fixtures() {
        use std::fmt::Write as _;
        if std::env::var_os("EDEN_BLESS").is_none() {
            return;
        }
        let hex = |v: &[u32]| -> String {
            v.iter()
                .map(|w| format!("0x{w:08x}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut text = String::from(FIXTURES_HEAD);
        for c in CASES {
            let got = compress_block(c.texels, enc_of(c.enc), mod_of(c.alpha_mod));
            let (first, second) = c.texels.split_at(8);
            let _ = write!(
                text,
                "    Case {{ name: \"{}\", enc: {}, alpha_mod: {}, words: &[{}],\n        \
                 texels: [{},\n                 {}] }},\n",
                c.name,
                c.enc,
                c.alpha_mod,
                hex(got.words()),
                hex(first),
                hex(second)
            );
        }
        text.push_str("];\n");
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/texture/dxt_encode/fixtures.rs"
        );
        let wrote = std::fs::write(path, text);
        assert!(wrote.is_ok(), "{path}: {wrote:?}");
    }

    /// Everything in `dxt_encode/fixtures.rs` above the first case.
    const FIXTURES_HEAD: &str = "\
//! Eden's own regression vectors for the DXT encoder, one block per input:
//! solid, black, white,
//! two colours, three gradients, six random opaque and six random any-alpha
//! blocks, fully transparent, punch-through, and three alpha patterns, for each
//! of `(enc, mod)` = `(1,0)`, `(2,0)`, `(3,0)`; random and ramp blocks for
//! `(2|3, 1|2)`; and three `DXTA` blocks `(3,3)`. Rewrite them from Eden's
//! output with `EDEN_BLESS=1` and the `bless_dxt_encode_fixtures` test.

#![allow(
    clippy::unreadable_literal,
    reason = \"texels and words, one 8-digit word per literal\"
)]

/// One input and the words Eden's encoder wrote for it.
pub(super) struct Case {
    pub(super) name: &'static str,
    pub(super) enc: u8,
    pub(super) alpha_mod: u8,
    pub(super) texels: [u32; 16],
    pub(super) words: &'static [u32],
}

#[rustfmt::skip]
pub(super) const CASES: &[Case] = &[
";

    #[test]
    fn dxt1_blocks_keep_their_expected_words() {
        check(1, 0);
    }

    #[test]
    fn dxt3_blocks_keep_their_expected_words() {
        check(2, 0);
    }

    #[test]
    fn dxt5_blocks_keep_their_expected_words() {
        check(3, 0);
    }

    #[test]
    fn premultiplied_blocks_keep_their_expected_words() {
        check(2, 1);
        check(3, 1);
    }

    #[test]
    fn luminance_blocks_keep_their_expected_words() {
        check(2, 2);
        check(3, 2);
    }

    #[test]
    fn dxta_blocks_are_the_alpha_half_only() {
        check(3, 3);
        let block = compress_block(
            [0xff00_0000; 16],
            AlphaEnc::Interpolated,
            AlphaMod::AlphaOnly,
        );
        assert_eq!(block.byte_len(), 8);
    }

    #[test]
    fn quantisers_match_the_client_thresholds() {
        // The first input mapping to each code.
        let first = |q: fn(u32) -> u32, codes: u32| -> Vec<u32> {
            (0..codes)
                .map(|k| (0..256).find(|&c| q(c) == k).unwrap_or(999))
                .collect()
        };
        assert_eq!(
            first(q5, 32),
            [
                0, 4, 12, 20, 28, 37, 45, 53, 61, 70, 78, 86, 94, 103, 111, 119, 127, 136, 144,
                152, 161, 169, 177, 185, 194, 202, 210, 218, 227, 235, 243, 251
            ]
        );
        let q6_first = first(q6, 64);
        assert_eq!(
            &q6_first[..17],
            [
                0, 2, 6, 10, 14, 18, 22, 26, 30, 34, 38, 42, 46, 50, 54, 58, 62
            ]
        );
        assert_eq!(&q6_first[32..35], [127, 132, 136]);
        assert_eq!(q6_first[63], 253);
    }

    #[test]
    fn block_bytes_are_the_words_little_endian() {
        let block = compress_block([0xff10_2030; 16], AlphaEnc::Dxt1, AlphaMod::None);
        assert_eq!(block.words(), [0x08e5_1106, 0]);
        assert_eq!(
            &block.to_le_bytes()[..8],
            [0x06, 0x11, 0xe5, 0x08, 0, 0, 0, 0]
        );
    }
}
