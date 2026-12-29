//! Writing an offscreen readback out as a BMP, with no encoder dependency.
//!
//! The offscreen path exists so a render can be *looked at* and
//! *compared*, and both need the pixels in a file. An image crate would be a
//! manifest edit and an admission argument for something used only by a
//! developer tool and a test; BMP is a header plus rows and is written here in
//! sixty lines.
//!
//! # Which BMP, and why not the simple one
//!
//! `BITMAPV4HEADER` with `BI_BITFIELDS` and explicit channel masks, 32 bits per
//! pixel. The obvious alternative -- 24-bit `BITMAPINFOHEADER` -- is shorter but
//! **discards alpha**, and a UI render's alpha is the part most likely to be
//! wrong: premultiplication, blend factors and clear-value alpha all land there,
//! and a format that cannot show the mistake is the wrong instrument for a
//! regression harness. V4 also carries `LCS_sRGB`, so a viewer is told how to
//! interpret the values rather than guessing.
//!
//! Rows are written **bottom-up** with a positive height. A negative height
//! (top-down) is legal and would save the reversal, but support for it is
//! patchier in older viewers and the reversal costs one iterator adaptor.
//!
//! # Colour order
//!
//! BMP stores each pixel as a little-endian `u32` under the masks below, which
//! is `B, G, R, A` on disk. The readback from `copy_image_to_buffer` on an
//! `R8G8B8A8_UNORM` image is `R, G, B, A`, so the two are swizzled here and
//! nowhere else.

use crate::{error::RenderError, texture::RGBA8_TEXEL_SIZE};

/// `BITMAPFILEHEADER` is 14 bytes.
const FILE_HEADER_LEN: u32 = 14;
/// `BITMAPV4HEADER` is 108 bytes.
const INFO_HEADER_LEN: u32 = 108;
/// 96 DPI, expressed as pixels per metre, which is what BMP stores.
const PIXELS_PER_METRE: i32 = 2835;

/// Encodes `pixels` -- row-major RGBA8, top row first -- as a BMP file.
///
/// # ⚠ The output is **32 bits per pixel**, not 24
///
/// A `BITMAPV4HEADER` with `BI_BITFIELDS` and explicit channel masks, four
/// bytes per pixel, no row padding needed. **Said here as well as in the module
/// docs because the module docs are not where the next reader looks.**
///
/// A throwaway reader that assumes the more common 24-bit `BITMAPINFOHEADER`
/// desynchronises by one byte per pixel and produces a **fine regular stipple**
/// that is stable across zoom levels and looks exactly like a renderer defect.
/// **The tell is that the cleared background is stippled too** — a clear is
/// uniform by construction, so no shader can produce that, and any pattern in
/// it is the reader's.
///
/// Parse the header rather than assuming it: `biBitCount` is at offset 28 and
/// `bfOffBits` -- where the pixel data starts -- is at offset 10.
///
/// # Errors
///
/// [`RenderError::TextureSizeMismatch`] if `pixels` is not exactly
/// `extent[0] * extent[1] * 4` bytes, or if the resulting file would not fit the
/// `u32` fields BMP uses for its sizes.
pub fn rgba8_to_bmp(pixels: &[u8], extent: [u32; 2]) -> Result<Vec<u8>, RenderError> {
    let [width, height] = extent;

    let expected = usize::try_from(width)
        .ok()
        .zip(usize::try_from(height).ok())
        .and_then(|(w, h)| w.checked_mul(h))
        .and_then(|texels| texels.checked_mul(RGBA8_TEXEL_SIZE));

    let mismatch = || RenderError::TextureSizeMismatch {
        width,
        height,
        expected: expected.unwrap_or(usize::MAX),
        actual: pixels.len(),
    };

    if expected != Some(pixels.len()) {
        return Err(mismatch());
    }

    // Every size below is a `u32` in the file format, so the arithmetic is
    // checked rather than allowed to wrap into a header that describes a
    // different image than the one appended after it.
    let image_bytes = width
        .checked_mul(height)
        .and_then(|texels| texels.checked_mul(4))
        .ok_or_else(mismatch)?;
    let pixel_offset = FILE_HEADER_LEN
        .checked_add(INFO_HEADER_LEN)
        .ok_or_else(mismatch)?;
    let file_len = pixel_offset.checked_add(image_bytes).ok_or_else(mismatch)?;

    let signed_width = i32::try_from(width).map_err(|_| mismatch())?;
    let signed_height = i32::try_from(height).map_err(|_| mismatch())?;

    let mut out = Vec::with_capacity(pixels.len().saturating_add(122));

    // BITMAPFILEHEADER
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&file_len.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // bfReserved1
    out.extend_from_slice(&0u16.to_le_bytes()); // bfReserved2
    out.extend_from_slice(&pixel_offset.to_le_bytes());

    // BITMAPV4HEADER
    out.extend_from_slice(&INFO_HEADER_LEN.to_le_bytes());
    out.extend_from_slice(&signed_width.to_le_bytes());
    out.extend_from_slice(&signed_height.to_le_bytes()); // positive: bottom-up
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    out.extend_from_slice(&3u32.to_le_bytes()); // BI_BITFIELDS
    out.extend_from_slice(&image_bytes.to_le_bytes());
    out.extend_from_slice(&PIXELS_PER_METRE.to_le_bytes());
    out.extend_from_slice(&PIXELS_PER_METRE.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // colours used
    out.extend_from_slice(&0u32.to_le_bytes()); // colours important
    out.extend_from_slice(&0x00ff_0000u32.to_le_bytes()); // red mask
    out.extend_from_slice(&0x0000_ff00u32.to_le_bytes()); // green mask
    out.extend_from_slice(&0x0000_00ffu32.to_le_bytes()); // blue mask
    out.extend_from_slice(&0xff00_0000u32.to_le_bytes()); // alpha mask
    out.extend_from_slice(b"BGRs"); // LCS_sRGB, stored big-endian by the format
    out.extend_from_slice(&[0u8; 36]); // CIEXYZTRIPLE endpoints, unused for sRGB
    out.extend_from_slice(&0u32.to_le_bytes()); // gamma red
    out.extend_from_slice(&0u32.to_le_bytes()); // gamma green
    out.extend_from_slice(&0u32.to_le_bytes()); // gamma blue

    // Pixel data, bottom row first, RGBA -> BGRA.
    let row_len = usize::try_from(width)
        .ok()
        .and_then(|w| w.checked_mul(RGBA8_TEXEL_SIZE))
        .ok_or_else(mismatch)?;

    if row_len > 0 {
        for row in pixels.chunks_exact(row_len).rev() {
            for texel in row.as_chunks::<RGBA8_TEXEL_SIZE>().0 {
                // `chunks_exact(4)` guarantees the length, so the four reads
                // cannot fail; `get` rather than indexing keeps
                // `indexing_slicing` satisfied without an allow.
                let channel = |i: usize| texel.get(i).copied().unwrap_or(0);
                out.push(channel(2)); // B
                out.push(channel(1)); // G
                out.push(channel(0)); // R
                out.push(channel(3)); // A
            }
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{FILE_HEADER_LEN, INFO_HEADER_LEN, rgba8_to_bmp};

    #[test]
    fn a_one_pixel_image_has_the_expected_header_and_swizzle() {
        let bmp = rgba8_to_bmp(&[1, 2, 3, 4], [1, 1]).expect("one pixel");

        assert_eq!(&bmp[..2], b"BM");
        let offset = usize::try_from(FILE_HEADER_LEN + INFO_HEADER_LEN).expect("122");
        assert_eq!(bmp.len(), offset + 4);
        assert_eq!(
            u32::from_le_bytes([bmp[2], bmp[3], bmp[4], bmp[5]]),
            u32::try_from(bmp.len()).expect("small")
        );
        assert_eq!(
            u32::from_le_bytes([bmp[10], bmp[11], bmp[12], bmp[13]]),
            FILE_HEADER_LEN + INFO_HEADER_LEN
        );
        // RGBA (1,2,3,4) is written B,G,R,A.
        assert_eq!(&bmp[offset..], &[3, 2, 1, 4]);
    }

    #[test]
    fn rows_are_written_bottom_up() {
        // Two rows of one pixel: top is red, bottom is green. BMP stores the
        // bottom row first, so green must appear before red.
        let pixels = [255, 0, 0, 255, 0, 255, 0, 255];
        let bmp = rgba8_to_bmp(&pixels, [1, 2]).expect("two rows");
        let offset = usize::try_from(FILE_HEADER_LEN + INFO_HEADER_LEN).expect("122");
        assert_eq!(&bmp[offset..offset + 4], &[0, 255, 0, 255], "bottom row");
        assert_eq!(&bmp[offset + 4..], &[0, 0, 255, 255], "top row");
    }

    #[test]
    fn a_pixel_buffer_that_does_not_match_the_extent_is_refused() {
        assert!(rgba8_to_bmp(&[0; 15], [2, 2]).is_err());
        assert!(rgba8_to_bmp(&[0; 17], [2, 2]).is_err());
        assert!(rgba8_to_bmp(&[0; 4], [u32::MAX, u32::MAX]).is_err());
    }

    #[test]
    fn a_zero_extent_yields_headers_and_no_rows() {
        let bmp = rgba8_to_bmp(&[], [0, 0]).expect("an empty image is still a file");
        assert_eq!(
            bmp.len(),
            usize::try_from(FILE_HEADER_LEN + INFO_HEADER_LEN).expect("122")
        );
    }
}
