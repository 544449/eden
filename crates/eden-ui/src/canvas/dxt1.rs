//! The download's DXT1 decompression: the client's DXT1 rule for the image.
//!
//! - Minimum valid input: `ceil(w/4) · ceil(h/4)` blocks of 8 bytes.
//! - Maximum allocation: `w · h · 4` bytes, with `w, h ≤ 4096` (a launcher
//!   image is at most 512×360; anything larger is refused).
//! - Truncated input, a zero or oversized dimension: `None`.
//!
//! The unpacking in front of it is NOT here: `eden-ui` has no `eden-compress`
//! edge, so the caller hands over the unpacked blocks.

use super::Image;

/// The largest side [`decode`] accepts.
pub const MAX_SIDE: u32 = 4096;

fn expand(c: u16) -> [u8; 3] {
    let r = u8::try_from((c >> 11) & 0x1F).unwrap_or(0);
    let g = u8::try_from((c >> 5) & 0x3F).unwrap_or(0);
    let b = u8::try_from(c & 0x1F).unwrap_or(0);
    [
        (r << 3) | (r >> 2),
        (g << 2) | (g >> 4),
        (b << 3) | (b >> 2),
    ]
}

fn mix(a: [u8; 3], b: [u8; 3], wa: u16, wb: u16) -> [u8; 3] {
    // Weights of 1 or 2 over bytes: no step can saturate.
    let d = wa.saturating_add(wb);
    let mut out = [0_u8; 3];
    for ((o, x), y) in out.iter_mut().zip(a).zip(b) {
        let v = u16::from(x)
            .saturating_mul(wa)
            .saturating_add(u16::from(y).saturating_mul(wb))
            .saturating_add(d >> 1)
            .checked_div(d)
            .unwrap_or(0);
        *o = u8::try_from(v).unwrap_or(u8::MAX);
    }
    out
}

/// The palette of one block: `c0 > c1` gives four opaque colours
/// `(2a+b+1)/3`, `(a+2b+1)/3`; otherwise three and index 3 transparent
/// (`None`), with `(a+b+1)/2`.
pub fn palette(c0: u16, c1: u16) -> [Option<[u8; 3]>; 4] {
    let a = expand(c0);
    let b = expand(c1);
    if c0 > c1 {
        [
            Some(a),
            Some(b),
            Some(mix(a, b, 2, 1)),
            Some(mix(a, b, 1, 2)),
        ]
    } else {
        [Some(a), Some(b), Some(mix(a, b, 1, 1)), None]
    }
}

/// Decodes `w × h` texels of DXT1 `blocks` into an [`Image`].
#[allow(
    clippy::many_single_char_names,
    reason = "the block's and texel's coordinates"
)]
pub fn decode(w: u32, h: u32, blocks: &[u8]) -> Option<Image> {
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return None;
    }
    let bw = w.div_ceil(4);
    let bh = h.div_ceil(4);
    let need = usize::try_from(u64::from(bw).checked_mul(u64::from(bh))?.checked_mul(8)?).ok()?;
    let blocks = blocks.get(..need)?;
    let mut rgba =
        vec![0u8; usize::try_from(u64::from(w).checked_mul(u64::from(h))?.checked_mul(4)?).ok()?];
    for (n, block) in blocks.as_chunks::<8>().0.iter().enumerate() {
        let n = u32::try_from(n).ok()?;
        let (bx, by) = (
            n.checked_rem(bw)?.checked_mul(4)?,
            n.checked_div(bw)?.checked_mul(4)?,
        );
        let c0 = u16::from_le_bytes([block[0], block[1]]);
        let c1 = u16::from_le_bytes([block[2], block[3]]);
        let bits = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);
        let pal = palette(c0, c1);
        for i in 0..16u32 {
            let (x, y) = (bx.checked_add(i & 3)?, by.checked_add(i >> 2)?);
            if x >= w || y >= h {
                continue;
            }
            let idx = usize::try_from((bits >> (i << 1)) & 3).ok()?;
            let Some(Some(rgb)) = pal.get(idx).copied() else {
                continue;
            };
            let at = u64::from(y)
                .checked_mul(u64::from(w))?
                .checked_add(u64::from(x))?
                .checked_mul(4)?;
            let at = usize::try_from(at).ok()?;
            if let Some(px) = rgba.get_mut(at..at.checked_add(4)?) {
                px.copy_from_slice(&[rgb[0], rgb[1], rgb[2], 0xFF]);
            }
        }
    }
    Some(Image { w, h, rgba })
}
