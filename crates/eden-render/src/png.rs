//! Writing an offscreen readback out as a PNG, with no encoder dependency.
//!
//! [`crate::bmp`]'s reason, for a second format: a headless map shot
//! (`eden-cli`'s `EDEN_SHOT`) has to be *looked at*, and the tools that look at
//! it read PNG and not BMP. No PNG or deflate crate is admitted,
//! and none is needed: a PNG whose
//! zlib stream is **stored** (`BTYPE = 00`, uncompressed) blocks is a valid PNG,
//! and the whole encoder is a header, a CRC-32 and an Adler-32.
//!
//! The cost is size — `4 * width * height` plus five bytes per 64 KiB — which
//! is irrelevant for a developer's screenshot.
//!
//! Source: the PNG (RFC 2083) and zlib/deflate (RFC 1950 / 1951) specifications.
//!
//! # Colour
//!
//! RGBA8, colour type 6, filter 0 on every row. The readback is already
//! `R, G, B, A`, so unlike [`crate::bmp`] there is no swizzle. Alpha is written
//! as given; a caller that wants what a window shows makes it opaque first.

use crate::{error::RenderError, texture::RGBA8_TEXEL_SIZE};

/// The eight-byte PNG signature.
const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// The largest payload one stored deflate block carries (`LEN` is a `u16`).
const STORED_BLOCK_MAX: usize = 0xFFFF;

/// Encodes `pixels` -- row-major RGBA8, top row first -- as a PNG file.
///
/// # Errors
///
/// [`RenderError::TextureSizeMismatch`] if `pixels` is not exactly
/// `extent[0] * extent[1] * 4` bytes, if either side is zero, or if a chunk
/// would not fit PNG's `u32` length field.
pub fn rgba8_to_png(pixels: &[u8], extent: [u32; 2]) -> Result<Vec<u8>, RenderError> {
    let [width, height] = extent;
    let row_len = usize::try_from(width)
        .ok()
        .and_then(|w| w.checked_mul(RGBA8_TEXEL_SIZE));
    let expected = row_len
        .zip(usize::try_from(height).ok())
        .and_then(|(r, h)| r.checked_mul(h));
    let mismatch = || RenderError::TextureSizeMismatch {
        width,
        height,
        expected: expected.unwrap_or(usize::MAX),
        actual: pixels.len(),
    };
    // A zero side is refused: PNG forbids it, and a viewer shown one reports a
    // corrupt file rather than an empty frame.
    let row_len = match row_len {
        Some(len) if len > 0 && height > 0 && expected == Some(pixels.len()) => len,
        _ => return Err(mismatch()),
    };

    // The filtered image: one filter-type byte (0, none) before every row.
    let mut raw = Vec::with_capacity(
        pixels
            .len()
            .saturating_add(usize::try_from(height).unwrap_or(0)),
    );
    for row in pixels.chunks_exact(row_len) {
        raw.push(0);
        raw.extend_from_slice(row);
    }

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    // bit depth 8, colour type 6 (RGBA), compression 0, filter 0, interlace 0.
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);

    let idat = zlib_stored(&raw);

    let mut out = Vec::with_capacity(idat.len().saturating_add(64));
    out.extend_from_slice(&SIGNATURE);
    chunk(&mut out, *b"IHDR", &ihdr).ok_or_else(mismatch)?;
    chunk(&mut out, *b"IDAT", &idat).ok_or_else(mismatch)?;
    chunk(&mut out, *b"IEND", &[]).ok_or_else(mismatch)?;
    Ok(out)
}

/// Appends one chunk: big-endian length, type, data, CRC over type and data.
/// `None` if the data is too long for the `u32` length field.
fn chunk(out: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) -> Option<()> {
    let len = u32::try_from(data.len()).ok()?;
    out.extend_from_slice(&len.to_be_bytes());
    let crc_from = out.len();
    out.extend_from_slice(&kind);
    out.extend_from_slice(data);
    let crc = crc32(out.get(crc_from..)?);
    out.extend_from_slice(&crc.to_be_bytes());
    Some(())
}

/// A zlib stream of stored deflate blocks: `78 01`, the blocks, Adler-32.
///
/// `78 01` is CMF = deflate with a 32 KiB window and FLG = "fastest" with the
/// check bits making `0x7801` a multiple of 31 — the header zlib itself writes
/// at level 0.
fn zlib_stored(raw: &[u8]) -> Vec<u8> {
    let blocks = raw.len().div_ceil(STORED_BLOCK_MAX).max(1);
    let mut out = Vec::with_capacity(
        raw.len()
            .saturating_add(blocks.saturating_mul(5))
            .saturating_add(6),
    );
    out.extend_from_slice(&[0x78, 0x01]);
    let mut chunks = raw.chunks(STORED_BLOCK_MAX).peekable();
    if chunks.peek().is_none() {
        // An empty stream still needs one final block.
        out.extend_from_slice(&[1, 0, 0, 0xFF, 0xFF]);
    }
    while let Some(block) = chunks.next() {
        let last = chunks.peek().is_none();
        out.push(u8::from(last)); // BFINAL, BTYPE = 00
        // `chunks(STORED_BLOCK_MAX)` bounds every block to a `u16`.
        let len = u16::try_from(block.len()).unwrap_or(u16::MAX);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(block);
    }
    out.extend_from_slice(&adler32(raw).to_be_bytes());
    out
}

/// CRC-32/ISO-HDLC, the one PNG specifies: `crc32fast`, Eden's one CRC-32
/// (the bit-at-a-time loop it replaced took 88 ms of a 3440x1392
/// screenshot; this, 0.7 ms).
fn crc32(data: &[u8]) -> u32 {
    crc32fast::hash(data)
}

/// Adler-32 (RFC 1950 §8.2), the modulo taken once per 5552 bytes (5.3 ms
/// of a 3440x1392 screenshot).
fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65_521;
    let (mut a, mut b) = (1_u32, 0_u32);
    // 5552 is the largest run whose sums cannot overflow a u32 before reducing.
    for run in data.chunks(5552) {
        for &byte in run {
            a = a.wrapping_add(u32::from(byte));
            b = b.wrapping_add(a);
        }
        a %= MOD;
        b %= MOD;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::{adler32, rgba8_to_png};

    /// A 2x1 image, `(255, 0, 0, 255)` then `(0, 128, 255, 64)`, encoded by an
    /// **independent** implementation: `CPython`'s `zlib.compress(raw, 0)`,
    /// `zlib.crc32` and `zlib.adler32` (level 0 emits exactly this stored-block
    /// stream with the same `78 01` header), assembled into the PNG chunk
    /// layout. Generated by:
    ///
    /// ```text
    /// raw = bytes([0, 255,0,0,255, 0,128,255,64])
    /// chunk = lambda t, d: pack('>I', len(d)) + t + d + pack('>I', crc32(t + d))
    /// sig + chunk(b'IHDR', pack('>IIBBBBB', 2, 1, 8, 6, 0, 0, 0))
    ///     + chunk(b'IDAT', zlib.compress(raw, 0)) + chunk(b'IEND', b'')
    /// ```
    const GOLDEN_2X1: [u8; 77] = [
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0xf4,
        0x22, 0x7f, 0x8a, 0x00, 0x00, 0x00, 0x14, 0x49, 0x44, 0x41, 0x54, 0x78, 0x01, 0x01, 0x09,
        0x00, 0xf6, 0xff, 0x00, 0xff, 0x00, 0x00, 0xff, 0x00, 0x80, 0xff, 0x40, 0x10, 0xba, 0x03,
        0xbe, 0x29, 0xdc, 0x61, 0x1c, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42,
        0x60, 0x82,
    ];

    #[test]
    fn a_small_image_matches_an_independent_encoder_byte_for_byte() {
        let pixels = [255, 0, 0, 255, 0, 128, 255, 64];
        let png = rgba8_to_png(&pixels, [2, 1]).expect("encodes");
        assert_eq!(png, GOLDEN_2X1);
    }

    /// Past 64 KiB the stream splits into several stored blocks, and only the
    /// last carries `BFINAL`. Walked structurally: every `LEN` is the one's
    /// complement of its `NLEN`, and the payloads reassemble the filtered rows.
    #[test]
    fn a_large_image_splits_into_stored_blocks_that_reassemble() {
        let (w, h) = (200_u32, 120_u32); // 96,120 filtered bytes: two blocks
        let pixels: Vec<u8> = (0..w * h * 4).map(|i| (i % 251) as u8).collect();
        let png = rgba8_to_png(&pixels, [w, h]).expect("encodes");
        let idat_len = u32::from_be_bytes(png[33..37].try_into().expect("4")) as usize;
        assert_eq!(&png[37..41], b"IDAT");
        let z = &png[41..41 + idat_len];
        assert_eq!(&z[..2], &[0x78, 0x01]);
        let (mut at, mut raw, mut finals) = (2, Vec::new(), Vec::new());
        loop {
            let header = z[at];
            let len = u16::from_le_bytes([z[at + 1], z[at + 2]]);
            let nlen = u16::from_le_bytes([z[at + 3], z[at + 4]]);
            assert_eq!(len, !nlen);
            raw.extend_from_slice(&z[at + 5..at + 5 + usize::from(len)]);
            finals.push(header);
            at += 5 + usize::from(len);
            if header & 1 == 1 {
                break;
            }
        }
        assert_eq!(finals, vec![0, 1]);
        assert_eq!(raw.len(), (h * (w * 4 + 1)) as usize);
        assert_eq!(
            u32::from_be_bytes(z[at..at + 4].try_into().expect("4")),
            adler32(&raw)
        );
    }

    #[test]
    fn a_wrong_size_or_an_empty_extent_is_refused() {
        assert!(rgba8_to_png(&[0; 7], [2, 1]).is_err());
        assert!(rgba8_to_png(&[], [0, 0]).is_err());
        assert!(rgba8_to_png(&[], [0, 5]).is_err());
    }
}
