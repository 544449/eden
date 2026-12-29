//! A JPEG file to a [`UiImage`]. The Completion window's hero portraits
//! are JPEGs (GWToolbox `CompletionWindow.cpp` 1057–1070,
//! `img/heros/hero_<id>.jpg`); the host fetches the bytes and inserts the
//! image with `Resources::insert_image`. The decoder is `zune-jpeg`, named
//! here only (the crate-boundary check).
//!
//! Untrusted input:
//! - **Minimum valid input**: a baseline or progressive JPEG stream
//!   (`SOI` … `EOI`); anything else is [`JpegError::Decode`].
//! - **Maximum allocation**: [`MAX_SIDE`] × [`MAX_SIDE`] × 4 bytes of output
//!   (16 MiB), checked by the decoder against the frame header before it
//!   allocates (`DecoderOptions::set_max_width` / `set_max_height`).
//! - **Truncation, an unknown marker, a bad table**: the decoder's error,
//!   [`JpegError::Decode`]; no panic path (`zune-jpeg` without its SIMD
//!   features forbids `unsafe`).
//!
//! Source: Eden-original glue over `zune-jpeg`; the portrait path is
//! GWToolbox's (above).

use std::io::Cursor;
use std::sync::Arc;

use eden_client::ui_art::UiImage;
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

/// The largest side Eden decodes, texels (the portraits are 128 or less).
pub const MAX_SIDE: usize = 2048;

/// Why a JPEG did not decode.
#[derive(Debug, PartialEq, Eq)]
pub enum JpegError {
    /// The decoder refused the stream (truncated, malformed, too large).
    Decode(String),
    /// The decoded buffer is not `4 · width · height` bytes.
    Size {
        /// Width.
        width: u32,
        /// Height.
        height: u32,
        /// Bytes decoded.
        got: usize,
    },
}

impl std::fmt::Display for JpegError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Decode(e) => write!(f, "jpeg decode: {e}"),
            Self::Size { width, height, got } => {
                write!(f, "jpeg decode: {got} bytes for {width}x{height} RGBA")
            }
        }
    }
}

impl std::error::Error for JpegError {}

/// Decodes `bytes` to an RGBA [`UiImage`] keyed `file_id` (an Eden-chosen
/// id for a runtime image: it is not an archive file).
///
/// # Errors
///
/// [`JpegError`] as above.
pub fn decode(file_id: u32, bytes: &[u8]) -> Result<UiImage, JpegError> {
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGBA)
        .set_max_width(MAX_SIDE)
        .set_max_height(MAX_SIDE);
    let mut decoder = JpegDecoder::new_with_options(Cursor::new(bytes), options);
    let rgba = decoder
        .decode()
        .map_err(|e| JpegError::Decode(format!("{e:?}")))?;
    let info = decoder
        .info()
        .ok_or_else(|| JpegError::Decode("no frame header".to_owned()))?;
    let (width, height) = (u32::from(info.width), u32::from(info.height));
    let want = usize::from(info.width)
        .saturating_mul(usize::from(info.height))
        .saturating_mul(4);
    if rgba.len() != want {
        return Err(JpegError::Size {
            width,
            height,
            got: rgba.len(),
        });
    }
    Ok(UiImage {
        file_id,
        width,
        height,
        rgba: Arc::from(rgba),
    })
}

/// A hand-made 8 × 8 greyscale baseline JPEG (in-repo fixture, 128
/// bytes): one block whose only coefficient is DC = 512 under an all-1
/// quantiser, so every texel is `128 + 512 / 8 = 192`. Tables: the
/// standard luminance DC table; an AC table with only EOB (`00`).
/// Entropy data: DC category 10 (`11111110`), `1000000000`, EOB, padding.
#[cfg(test)]
pub(crate) const GREY_8X8: &[u8] = &[
    0xFF, 0xD8, // SOI
    0xFF, 0xDB, 0x00, 0x43, 0x00, // DQT, table 0, 8-bit
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, //
    0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x08, 0x00, 0x08, 0x01, 0x01, 0x11, 0x00, // SOF0
    0xFF, 0xC4, 0x00, 0x1F, 0x00, // DHT DC 0: the standard luminance table
    0x00, 0x01, 0x05, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, //
    0xFF, 0xC4, 0x00, 0x14, 0x10, // DHT AC 0: EOB alone, code `00`
    0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, //
    0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00, // SOS
    0xFE, 0x80, 0x0F, // the block
    0xFF, 0xD9, // EOI
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The fixture decodes to an 8 × 8 RGBA image of grey 192, opaque; a
    /// truncated stream is an error, not a panic.
    #[test]
    fn a_tiny_jpeg_decodes_to_rgba_and_a_truncated_one_fails() {
        let image = decode(7, GREY_8X8).expect("the fixture decodes");
        assert_eq!((image.file_id, image.width, image.height), (7, 8, 8));
        assert_eq!(image.rgba.len(), 8 * 8 * 4);
        for px in image.rgba.as_chunks::<4>().0 {
            assert!(
                px[0].abs_diff(192) <= 1 && px[0] == px[1] && px[1] == px[2],
                "{px:?}"
            );
            assert_eq!(px[3], 0xFF);
        }
        assert!(decode(7, &GREY_8X8[..40]).is_err());
    }
}
