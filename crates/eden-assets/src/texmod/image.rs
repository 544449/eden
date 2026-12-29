//! A pack entry's image, decoded to what Eden uploads in place of the
//! original: straight `R8G8B8A8` levels.
//!
//! # The readers
//!
//! - **`.dds`**: [`crate::texture::dds`], every level the file carries, each
//!   expanded like level 0. gMod creates an `X8R8G8B8` (BGRX) replacement as
//!   `A8R8G8B8` ("BGRX is treated as BGRA"), so its fourth byte is
//!   read as alpha here too ([`DdsFormat::X8R8G8B8`] → `A8R8G8B8`).
//!   A 32-bit DDS with `A8B8G8R8` masks, which the client's reader refuses,
//!   is read here (level 0 only): packs carry them. So is a 24-bit
//!   `R8G8B8` one, opaque, which that reader takes for four bytes a texel.
//! - **`.tga`**: image types 2 and 3 (true-colour and grey) and their RLE
//!   forms 10 and 11, at 8, 16, 24 or 32 bits; origin bit 5 (top-left) and
//!   bit 4 (right-to-left) honoured; an alpha only when the descriptor
//!   declares alpha bits. Colour-mapped TGAs are refused.
//! - **`.bmp`**: `BITMAPINFOHEADER` and its V4/V5 extensions, uncompressed
//!   (`BI_RGB`) 8-bit palettised, 24- and 32-bit (32-bit opaque), and
//!   `BI_BITFIELDS` 16/32-bit with their masks (an alpha mask honoured);
//!   bottom-up or top-down (negative height). RLE is refused.
//! - **`.png`**: 8-bit grey, grey+alpha, RGB and RGBA, not interlaced, read by
//!   content (an entry named `.dds` may hold one). `miniz_oxide` inflates;
//!   chunk CRCs are not checked. Palettised, 16-bit and interlaced PNGs are
//!   refused.
//! - **JPEG is not read.** An entry in another format is
//!   [`ImageError::Unsupported`], and the texture keeps its original.
//!
//! **Mips**: a DDS keeps its authored levels; an image with one
//! level reports it ([`Replacement::needs_mips`]) and the renderer makes the
//! chain. Nothing is generated here.
//!
//! # The parser questions
//!
//! 1. **Minimum valid input.** TGA: the 18-byte header and one texel. BMP:
//!    the 14-byte file header, a 40-byte info header and one row. DDS: as
//!    [`crate::texture::dds`] (129 bytes).
//! 2. **Maximum allocation.** Dimensions above
//!    [`crate::texture::DEFAULT_DIMENSION_CAP`] are refused before anything
//!    is allocated, so a level is at most 256 MiB of RGBA and a DDS chain at
//!    most a third more. The RGBA is sized from the checked dimensions, never
//!    from a count in the file.
//! 3. **Truncation, unknown version, invalid offset.** A short header, a
//!    short pixel array, an RLE packet running past the image or the input,
//!    a pixel offset outside the file: [`ImageError`], never a partial
//!    image. Unknown TGA types, BMP compressions or header sizes are
//!    [`ImageError::Unsupported`].
//!
//! Source: the TGA and BMP layouts are their public specifications
//! (Truevision TGA 2.0, Microsoft `BITMAPINFOHEADER`). Eden-original code;
//! no gMod code transcribed.

// Every product below is of dimensions `checked_dims` capped at 8192 and a
// texel size of at most 4: 8192² × 4 fits a `usize` on every target Eden
// builds for, so these sums and products cannot wrap.
#![allow(clippy::arithmetic_side_effects, clippy::integer_division)]

use eden_core::{Cursor, CursorError};

use crate::texture::dds::{DdsError, DdsFormat, DdsImage};
use crate::texture::{DEFAULT_DIMENSION_CAP, TextureFormat};

/// Bytes of one straight RGBA8 texel.
const RGBA: usize = 4;

/// A decoded replacement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacement {
    /// Level-0 width in texels.
    pub width: u32,
    /// Level-0 height in texels.
    pub height: u32,
    /// Straight RGBA8 levels, level 0 first, rows top first.
    pub levels: Vec<Vec<u8>>,
}

impl Replacement {
    /// Whether the renderer must make the mip chain: the image brought only
    /// level 0.
    #[must_use]
    pub fn needs_mips(&self) -> bool {
        self.levels.len() <= 1
    }
}

/// Why an entry would not decode.
#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    /// A format, type or compression this module does not read.
    #[error("{0} images are not read")]
    Unsupported(String),
    /// A zero side, or one over the cap.
    #[error("image {width}x{height} is empty or over the {DEFAULT_DIMENSION_CAP} cap")]
    Dimensions {
        /// The declared width.
        width: u32,
        /// The declared height.
        height: u32,
    },
    /// Texels or an RLE run past the image or the input.
    #[error("image data runs past the input")]
    Truncated,
    /// A header field past the input.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The DDS reader refused.
    #[error(transparent)]
    Dds(#[from] DdsError),
}

/// Decodes `bytes` by its entry's extension (`dds`, `tga`, `bmp`, lower
/// case).
///
/// # Errors
///
/// [`ImageError`] (see the module docs).
pub fn decode(extension: &str, bytes: &[u8]) -> Result<Replacement, ImageError> {
    if bytes.starts_with(&PNG_MAGIC) {
        return decode_png(bytes);
    }
    match extension {
        "dds" => decode_dds(bytes),
        "tga" => decode_tga(bytes),
        "bmp" => decode_bmp(bytes),
        other => Err(ImageError::Unsupported(other.to_owned())),
    }
}

fn checked_dims(width: u32, height: u32) -> Result<(usize, usize), ImageError> {
    let cap = u32::from(DEFAULT_DIMENSION_CAP);
    if width == 0 || height == 0 || width > cap || height > cap {
        return Err(ImageError::Dimensions { width, height });
    }
    let w = usize::try_from(width).map_err(|_| ImageError::Dimensions { width, height })?;
    let h = usize::try_from(height).map_err(|_| ImageError::Dimensions { width, height })?;
    Ok((w, h))
}

/// Bytes of DDS level `level` of a `w × h` image in `format`
/// (the level size calculation, as [`crate::texture::dds`] sizes level 0).
fn dds_level_bytes(format: DdsFormat, width: u32, height: u32, level: u32) -> u64 {
    let w = (width >> level).max(1);
    let h = (height >> level).max(1);
    match format {
        DdsFormat::Block(f) => {
            u64::from(w.div_ceil(4)) * u64::from(h.div_ceil(4)) * u64::from(f.block_bytes())
        }
        other => u64::from(w) * u64::from(h) * u64::from(other.bits_per_texel()) / 8,
    }
}

/// Every level of a DDS replacement, expanded.
/// Where a `DDS ` header keeps its height and width, its pixel format's
/// `FourCC`, bit count and four masks, and where the texels start.
const DDS_HEIGHT_AT: usize = 12;
const DDS_FOURCC_AT: usize = 84;
const DDS_TEXELS_AT: usize = 128;
/// `D3DFMT_A8B8G8R8`'s R, G and B masks: the bytes are already R, G, B, A.
const ABGR_MASKS: [u32; 3] = [0xFF, 0xFF00, 0x00FF_0000];
const ABGR_BITS: u32 = 32;
/// `D3DFMT_R8G8B8`'s: the bytes are B, G, R.
const BGR_MASKS: [u32; 3] = [0x00FF_0000, 0xFF00, 0xFF];
const BGR_BITS: u32 = 24;

/// Level 0 of a DDS in a format pack authors save and [`DdsImage`], which
/// reads as the client does, refuses or misreads: `A8B8G8R8` / `X8B8G8R8`
/// (seen in published texmod packs) and `R8G8B8`. `Ok(None)` for any other.
fn decode_dds_pack_only(bytes: &[u8]) -> Result<Option<Replacement>, ImageError> {
    let mut cur = Cursor::new(bytes).at(DDS_HEIGHT_AT)?;
    let (height, width) = (cur.u32_le()?, cur.u32_le()?);
    let mut cur = Cursor::new(bytes).at(DDS_FOURCC_AT)?;
    let (fourcc, bits) = (cur.u32_le()?, cur.u32_le()?);
    let masks = [cur.u32_le()?, cur.u32_le()?, cur.u32_le()?];
    let alpha = cur.u32_le()? != 0;
    let bgr = match (bits, masks) {
        (ABGR_BITS, ABGR_MASKS) => false,
        (BGR_BITS, BGR_MASKS) if fourcc == 0 => true,
        _ => return Ok(None),
    };
    let (w, h) = checked_dims(width, height)?;
    let texel_bytes = if bgr { 3 } else { RGBA };
    let texels = bytes
        .get(DDS_TEXELS_AT..DDS_TEXELS_AT + w * h * texel_bytes)
        .ok_or(ImageError::Truncated)?;
    let mut rgba = if bgr {
        texels
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[blue, green, red]| [red, green, blue, u8::MAX])
            .collect()
    } else {
        texels.to_vec()
    };
    if !alpha {
        for texel in rgba.as_chunks_mut::<RGBA>().0 {
            texel[3] = u8::MAX;
        }
    }
    Ok(Some(Replacement {
        width,
        height,
        levels: vec![rgba],
    }))
}

fn decode_dds(bytes: &[u8]) -> Result<Replacement, ImageError> {
    if let Some(image) = decode_dds_pack_only(bytes)? {
        return Ok(image);
    }
    let image = DdsImage::parse(bytes)?;
    // BGRX is read as BGRA (gMod's replacement format).
    let format = match image.format {
        DdsFormat::X8R8G8B8 => DdsFormat::A8R8G8B8,
        DdsFormat::Block(TextureFormat::Dxt1) => image.format,
        other => other,
    };
    let start = (image.level0.as_ptr() as usize).saturating_sub(bytes.as_ptr() as usize);
    let mut at = start;
    let mut levels = Vec::new();
    for level in 0..image.levels {
        let width = (image.width >> level).max(1);
        let height = (image.height >> level).max(1);
        let len = usize::try_from(dds_level_bytes(
            image.format,
            image.width,
            image.height,
            level,
        ))
        .map_err(|_| ImageError::Truncated)?;
        let texels = bytes.get(at..at + len).ok_or(ImageError::Truncated)?;
        at += len;
        let one = DdsImage {
            width,
            height,
            format,
            levels: 1,
            level0: texels,
        };
        let (w, h) = checked_dims(width, height)?;
        let mut rgba = vec![0_u8; w * h * RGBA];
        one.decode_level0_into(&mut rgba)?;
        levels.push(rgba);
    }
    Ok(Replacement {
        width: image.width,
        height: image.height,
        levels,
    })
}

/// Expands a 16-bit `A1R5G5B5` texel (TGA and BMP's 16-bit layout).
fn argb1555(v: u16, alpha: bool) -> [u8; 4] {
    let five = |s: u16| {
        let x = (v >> s) & 0x1F;
        u8::try_from((x << 3) | (x >> 2)).unwrap_or(u8::MAX)
    };
    let a = if alpha && v & 0x8000 == 0 { 0 } else { 255 };
    [five(10), five(5), five(0), a]
}

/// One TGA texel of `bytes_per` bytes as RGBA.
fn tga_texel(px: &[u8], grey: bool, alpha_bits: u8) -> [u8; 4] {
    match (grey, px) {
        (true, [l]) => [*l, *l, *l, 255],
        (true, [l, a]) => [*l, *l, *l, if alpha_bits > 0 { *a } else { 255 }],
        (false, [lo, hi]) => argb1555(u16::from_le_bytes([*lo, *hi]), alpha_bits > 0),
        (false, [b, g, r]) => [*r, *g, *b, 255],
        (false, [b, g, r, a]) => [*r, *g, *b, if alpha_bits > 0 { *a } else { 255 }],
        _ => [0, 0, 0, 255],
    }
}

/// A TGA file (see the module docs).
/// A PNG file's first eight bytes.
const PNG_MAGIC: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// The one bit depth read.
const PNG_DEPTH: u8 = 8;

/// PNG row filter 3's and 4's predictors (PNG specification §9.2).
fn png_average(left: u8, up: u8) -> u8 {
    u8::try_from(u16::midpoint(u16::from(left), u16::from(up))).unwrap_or(u8::MAX)
}

fn png_paeth(left: u8, up: u8, corner: u8) -> u8 {
    let p = i16::from(left) + i16::from(up) - i16::from(corner);
    let (pa, pb, pc) = (
        (p - i16::from(left)).abs(),
        (p - i16::from(up)).abs(),
        (p - i16::from(corner)).abs(),
    );
    if pa <= pb && pa <= pc {
        left
    } else if pb <= pc {
        up
    } else {
        corner
    }
}

#[allow(
    clippy::many_single_char_names,
    reason = "w, h and r, g, b, a are the conventional names for image dimensions and channels"
)]
fn decode_png(bytes: &[u8]) -> Result<Replacement, ImageError> {
    let be = |b: [u8; 4]| u32::from_be_bytes(b);
    let mut cur = Cursor::new(bytes);
    cur.skip(PNG_MAGIC.len())?;
    let mut header = None;
    let mut packed = Vec::new();
    loop {
        let len = usize::try_from(be(cur.array()?)).map_err(|_| ImageError::Truncated)?;
        let kind: [u8; 4] = cur.array()?;
        let data = cur.take(len)?;
        cur.skip(4)?; // CRC, not checked
        match &kind {
            b"IHDR" => {
                let mut ihdr = Cursor::new(data);
                let (width, height) = (be(ihdr.array()?), be(ihdr.array()?));
                let [depth, colour, _, _, interlace] = ihdr.array()?;
                header = Some((width, height, depth, colour, interlace));
            }
            b"IDAT" => packed.extend_from_slice(data),
            b"IEND" => break,
            _ => {}
        }
    }
    let (width, height, depth, colour, interlace) = header.ok_or(ImageError::Truncated)?;
    // Samples per texel by colour type: grey, RGB, grey+alpha, RGBA.
    let per = match (depth, colour, interlace) {
        (PNG_DEPTH, 0, 0) => 1,
        (PNG_DEPTH, 2, 0) => 3,
        (PNG_DEPTH, 4, 0) => 2,
        (PNG_DEPTH, 6, 0) => 4,
        _ => {
            return Err(ImageError::Unsupported(format!(
                "png depth {depth} colour type {colour} interlace {interlace}"
            )));
        }
    };
    let (w, h) = checked_dims(width, height)?;
    let stride = w * per;
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&packed, (stride + 1) * h)
        .map_err(|_| ImageError::Truncated)?;
    if raw.len() != (stride + 1) * h {
        return Err(ImageError::Truncated);
    }
    let mut prior = vec![0_u8; stride];
    let mut rgba = Vec::with_capacity(w * h * RGBA);
    for line in raw.chunks_exact(stride + 1) {
        let (&filter, line) = line.split_first().ok_or(ImageError::Truncated)?;
        let mut row: Vec<u8> = Vec::with_capacity(stride);
        for (i, &byte) in line.iter().enumerate() {
            let back = i.checked_sub(per);
            let left = back.and_then(|at| row.get(at)).copied().unwrap_or(0);
            let corner = back.and_then(|at| prior.get(at)).copied().unwrap_or(0);
            let up = prior.get(i).copied().unwrap_or(0);
            let predicted = match filter {
                0 => 0,
                1 => left,
                2 => up,
                3 => png_average(left, up),
                4 => png_paeth(left, up, corner),
                other => return Err(ImageError::Unsupported(format!("png filter {other}"))),
            };
            row.push(byte.wrapping_add(predicted));
        }
        for texel in row.chunks_exact(per) {
            rgba.extend_from_slice(&match *texel {
                [l] => [l, l, l, u8::MAX],
                [l, a] => [l, l, l, a],
                [r, g, b] => [r, g, b, u8::MAX],
                [r, g, b, a] => [r, g, b, a],
                _ => return Err(ImageError::Truncated),
            });
        }
        prior = row;
    }
    Ok(Replacement {
        width,
        height,
        levels: vec![rgba],
    })
}

fn decode_tga(bytes: &[u8]) -> Result<Replacement, ImageError> {
    const HEADER: usize = 18;
    let mut cur = Cursor::new(bytes);
    let id_len = usize::from(cur.u8()?);
    let colour_map = cur.u8()?;
    let kind = cur.u8()?;
    cur.skip(5)?; // colour-map spec
    cur.skip(4)?; // origin x, y
    let width = u32::from(cur.u16_le()?);
    let height = u32::from(cur.u16_le()?);
    let depth = cur.u8()?;
    let descriptor = cur.u8()?;
    debug_assert_eq!(cur.position(), HEADER);
    let (grey, rle) = match kind {
        2 => (false, false),
        3 => (true, false),
        10 => (false, true),
        11 => (true, true),
        other => return Err(ImageError::Unsupported(format!("tga type {other}"))),
    };
    if colour_map != 0 {
        return Err(ImageError::Unsupported("colour-mapped tga".into()));
    }
    let per = match (grey, depth) {
        (true, 8) => 1,
        (_, 16) => 2,
        (false, 24) => 3,
        (false, 32) => 4,
        _ => return Err(ImageError::Unsupported(format!("tga depth {depth}"))),
    };
    let (w, h) = checked_dims(width, height)?;
    cur.skip(id_len)?;
    let alpha_bits = descriptor & 0x0F;
    let count = w * h;
    let mut texels: Vec<[u8; 4]> = Vec::with_capacity(count);
    if rle {
        while texels.len() < count {
            let head = cur.u8()?;
            let run = usize::from(head & 0x7F) + 1;
            if texels.len() + run > count {
                return Err(ImageError::Truncated);
            }
            if head & 0x80 != 0 {
                let px = tga_texel(cur.take(per)?, grey, alpha_bits);
                texels.extend(std::iter::repeat_n(px, run));
            } else {
                for _ in 0..run {
                    texels.push(tga_texel(cur.take(per)?, grey, alpha_bits));
                }
            }
        }
    } else {
        let raw = cur.take(count.checked_mul(per).ok_or(ImageError::Truncated)?)?;
        texels.extend(
            raw.chunks_exact(per)
                .map(|px| tga_texel(px, grey, alpha_bits)),
        );
    }
    // Bit 5 set: the first row is the top; clear: the bottom. Bit 4: the
    // first column is the right.
    let top_down = descriptor & 0x20 != 0;
    let right_to_left = descriptor & 0x10 != 0;
    let mut rgba = Vec::with_capacity(count * RGBA);
    for y in 0..h {
        let row = if top_down { y } else { h - 1 - y };
        for x in 0..w {
            let col = if right_to_left { w - 1 - x } else { x };
            let px = texels.get(row * w + col).ok_or(ImageError::Truncated)?;
            rgba.extend_from_slice(px);
        }
    }
    Ok(Replacement {
        width,
        height,
        levels: vec![rgba],
    })
}

/// A channel read through a BMP bit mask, scaled to 8 bits; `None` for an
/// empty mask.
fn masked(v: u32, mask: u32) -> Option<u8> {
    if mask == 0 {
        return None;
    }
    let shift = mask.trailing_zeros();
    let bits = (mask >> shift).count_ones();
    let max = (1_u64 << bits) - 1;
    let x = u64::from((v & mask) >> shift);
    u8::try_from((x * 255 + max / 2) / max).ok()
}

/// A BMP's channel masks (`BI_BITFIELDS`: after a 40-byte header, inside a
/// V2+ one) and its palette (8-bit: after the header and any masks, `used`
/// entries or 256).
fn bmp_tables(
    bytes: &[u8],
    (info_at, info_size): (usize, u32),
    bitfields: bool,
    (depth, used): (u16, u32),
) -> Result<([u32; 4], Vec<[u8; 4]>), ImageError> {
    /// `BITMAPINFOHEADER`'s size, and the first header size carrying alpha.
    const INFO_V1: u32 = 40;
    const WITH_ALPHA: u32 = 56;
    const MASKS_AFTER_V1: usize = 12;
    const MAX_PALETTE: u32 = 256;
    let mut masks = [0_u32; 4];
    if bitfields {
        let mut m = Cursor::new(bytes).at(info_at + 40)?;
        let n = if info_size >= WITH_ALPHA { 4 } else { 3 };
        for mask in masks.iter_mut().take(n) {
            *mask = m.u32_le()?;
        }
    }
    if depth != 8 {
        return Ok((masks, Vec::new()));
    }
    let after_masks = if bitfields && info_size == INFO_V1 {
        MASKS_AFTER_V1
    } else {
        0
    };
    let palette_at =
        info_at + usize::try_from(info_size).map_err(|_| ImageError::Truncated)? + after_masks;
    let n = if used == 0 {
        MAX_PALETTE
    } else {
        used.min(MAX_PALETTE)
    };
    let n = usize::try_from(n).map_err(|_| ImageError::Truncated)?;
    let raw = Cursor::new(bytes).at(palette_at)?.take(n * 4)?;
    let palette = raw
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&[blue, green, red, _]| [red, green, blue, u8::MAX])
        .collect();
    Ok((masks, palette))
}

/// A BMP file (see the module docs).
fn decode_bmp(bytes: &[u8]) -> Result<Replacement, ImageError> {
    const BI_RGB: u32 = 0;
    const BI_BITFIELDS: u32 = 3;
    let mut cur = Cursor::new(bytes);
    if cur.array::<2>()? != *b"BM" {
        return Err(ImageError::Unsupported("not a bmp".into()));
    }
    cur.skip(8)?; // file size, reserved
    let pixels_at = usize::try_from(cur.u32_le()?).map_err(|_| ImageError::Truncated)?;
    let info_at = cur.position();
    let info_size = cur.u32_le()?;
    if !matches!(info_size, 40 | 52 | 56 | 108 | 124) {
        return Err(ImageError::Unsupported(format!("bmp header {info_size}")));
    }
    let width = cur.i32_le()?;
    let height = cur.i32_le()?;
    cur.skip(2)?; // planes
    let depth = cur.u16_le()?;
    let compression = cur.u32_le()?;
    cur.skip(12)?; // image size, resolution
    let used = cur.u32_le()?;
    cur.skip(4)?; // important colours
    if !matches!(
        (compression, depth),
        (BI_RGB, 8 | 16 | 24 | 32) | (BI_BITFIELDS, 16 | 32)
    ) {
        return Err(ImageError::Unsupported(format!(
            "bmp compression {compression} depth {depth}"
        )));
    }
    let top_down = height < 0;
    let (w32, h32) = (width.unsigned_abs(), height.unsigned_abs());
    if width < 0 {
        return Err(ImageError::Dimensions {
            width: w32,
            height: h32,
        });
    }
    let (w, h) = checked_dims(w32, h32)?;
    let bitfields = compression == BI_BITFIELDS;
    let (masks, palette) = bmp_tables(bytes, (info_at, info_size), bitfields, (depth, used))?;
    let texel = |px: &[u8]| -> [u8; 4] {
        if compression == BI_BITFIELDS {
            let v = match *px {
                [lo, hi] => u32::from(u16::from_le_bytes([lo, hi])),
                [b0, b1, b2, b3] => u32::from_le_bytes([b0, b1, b2, b3]),
                _ => 0,
            };
            let [red, green, blue, alpha] = masks;
            return [
                masked(v, red).unwrap_or(0),
                masked(v, green).unwrap_or(0),
                masked(v, blue).unwrap_or(0),
                masked(v, alpha).unwrap_or(u8::MAX),
            ];
        }
        match *px {
            [index] => palette
                .get(usize::from(index))
                .copied()
                .unwrap_or([0, 0, 0, u8::MAX]),
            [lo, hi] => argb1555(u16::from_le_bytes([lo, hi]), false),
            // 32-bit `BI_RGB` is opaque: its fourth byte is reserved.
            [blue, green, red] | [blue, green, red, _] => [red, green, blue, u8::MAX],
            _ => [0, 0, 0, u8::MAX],
        }
    };
    let per = usize::from(depth >> 3);
    // Rows pad to four bytes.
    let stride = (w * per).div_ceil(4) * 4;
    let pixels = Cursor::new(bytes)
        .at(pixels_at)?
        .take(stride.checked_mul(h).ok_or(ImageError::Truncated)?)?;
    let mut rgba = Vec::with_capacity(w * h * RGBA);
    for y in 0..h {
        let row = if top_down { y } else { h - 1 - y };
        let line = pixels
            .get(row * stride..row * stride + w * per)
            .ok_or(ImageError::Truncated)?;
        for px in line.chunks_exact(per) {
            rgba.extend_from_slice(&texel(px));
        }
    }
    Ok(Replacement {
        width: w32,
        height: h32,
        levels: vec![rgba],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A TGA header for `w × h`, type `kind`, `depth` bits, `descriptor`.
    fn tga_header(kind: u8, w: u16, h: u16, depth: u8, descriptor: u8) -> Vec<u8> {
        let mut b = vec![0, 0, kind, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        b.extend_from_slice(&w.to_le_bytes());
        b.extend_from_slice(&h.to_le_bytes());
        b.extend_from_slice(&[depth, descriptor]);
        b
    }

    /// TGA: 32-bit bottom-up with alpha, its RLE form, 24-bit top-down, and
    /// grey; an over-long RLE run is refused. Fails when the origin bit is
    /// ignored.
    #[test]
    fn tga_reads_its_origin_alpha_and_runs() {
        // 2×2, bottom-up (bit 5 clear): the file's first row is the bottom.
        let mut raw = tga_header(2, 2, 2, 32, 8);
        // BGRA: bottom row red, green; top row blue, white half alpha.
        raw.extend_from_slice(&[
            0, 0, 255, 255, 0, 255, 0, 255, 255, 0, 0, 255, 255, 255, 255, 128,
        ]);
        let img = decode("tga", &raw).expect("decodes");
        assert_eq!(
            img.levels[0],
            [
                0, 0, 255, 255, 255, 255, 255, 128, 255, 0, 0, 255, 0, 255, 0, 255
            ]
        );
        assert!(img.needs_mips());
        // The same as RLE: a repeat of two reds, then two literals.
        let mut rle = tga_header(10, 2, 2, 32, 8);
        rle.extend_from_slice(&[
            0x81, 0, 0, 255, 255, 0x01, 255, 0, 0, 255, 255, 255, 255, 128,
        ]);
        let img = decode("tga", &rle).expect("decodes");
        assert_eq!(&img.levels[0][8..], [255, 0, 0, 255, 255, 0, 0, 255]);
        // 24-bit top-down: no alpha, rows as stored.
        let mut top = tga_header(2, 1, 2, 24, 0x20);
        top.extend_from_slice(&[1, 2, 3, 4, 5, 6]);
        assert_eq!(
            decode("tga", &top).expect("decodes").levels[0],
            [3, 2, 1, 255, 6, 5, 4, 255]
        );
        // Grey.
        let mut grey = tga_header(3, 1, 1, 8, 0);
        grey.push(9);
        assert_eq!(
            decode("tga", &grey).expect("decodes").levels[0],
            [9, 9, 9, 255]
        );
        // A run past the image, a truncated body, a colour map, 0×0.
        let mut over = tga_header(10, 1, 1, 24, 0);
        over.extend_from_slice(&[0x81, 1, 2, 3]);
        assert!(matches!(decode("tga", &over), Err(ImageError::Truncated)));
        assert!(decode("tga", &tga_header(2, 2, 2, 32, 0)).is_err());
        let mut mapped = tga_header(2, 1, 1, 24, 0);
        mapped[1] = 1;
        assert!(matches!(
            decode("tga", &mapped),
            Err(ImageError::Unsupported(_))
        ));
        assert!(matches!(
            decode("tga", &tga_header(2, 0, 1, 24, 0)),
            Err(ImageError::Dimensions { .. })
        ));
    }

    /// A BMP of `w × h` (negative `h` for top-down), `depth` bits, `BI_RGB`.
    fn bmp(w: i32, h: i32, depth: u16, pixels: &[u8]) -> Vec<u8> {
        let mut b = b"BM".to_vec();
        b.extend_from_slice(&0_u32.to_le_bytes());
        b.extend_from_slice(&0_u32.to_le_bytes());
        b.extend_from_slice(&54_u32.to_le_bytes());
        b.extend_from_slice(&40_u32.to_le_bytes());
        b.extend_from_slice(&w.to_le_bytes());
        b.extend_from_slice(&h.to_le_bytes());
        b.extend_from_slice(&1_u16.to_le_bytes());
        b.extend_from_slice(&depth.to_le_bytes());
        b.extend_from_slice(&[0; 24]);
        b.extend_from_slice(pixels);
        b
    }

    /// BMP: 24-bit bottom-up with row padding, top-down; a short pixel array
    /// and RLE are refused. Fails when the row padding is dropped.
    #[test]
    fn bmp_reads_its_rows_and_padding() {
        // 1×2 24-bit: rows are 3 bytes padded to 4. Bottom row first.
        let img = decode("bmp", &bmp(1, 2, 24, &[1, 2, 3, 0, 4, 5, 6, 0])).expect("decodes");
        assert_eq!(img.levels[0], [6, 5, 4, 255, 3, 2, 1, 255]);
        let img = decode("bmp", &bmp(1, -2, 24, &[1, 2, 3, 0, 4, 5, 6, 0])).expect("decodes");
        assert_eq!(img.levels[0], [3, 2, 1, 255, 6, 5, 4, 255]);
        assert!(decode("bmp", &bmp(1, 2, 24, &[1, 2, 3, 0, 4])).is_err());
        let mut rle = bmp(1, 1, 8, &[0; 4]);
        rle[30] = 1; // BI_RLE8
        assert!(matches!(
            decode("bmp", &rle),
            Err(ImageError::Unsupported(_))
        ));
        assert!(matches!(
            decode("jpg", &[]),
            Err(ImageError::Unsupported(_))
        ));
    }

    /// An uncompressed `w × h` DDS of `mips` levels and `bits` a texel, masks
    /// B ff, G ff00, R ff0000, no alpha.
    fn dds((w, h): (u32, u32), mips: u32, bits: u32, texels: &[u8]) -> Vec<u8> {
        let mut head = [0_u32; 31];
        head[0] = 124; // dwSize
        head[1] = 0x1007 | 0x20000; // CAPS|HEIGHT|WIDTH|PIXELFORMAT|MIPMAPCOUNT
        head[2] = h;
        head[3] = w;
        head[6] = mips;
        head[18] = 32; // ddspf.dwSize
        head[19] = 0x40; // DDPF_RGB
        head[21] = bits;
        head[22] = 0x00ff_0000;
        head[23] = 0xff00;
        head[24] = 0xff;
        let mut d = b"DDS ".to_vec();
        d.extend(head.iter().flat_map(|v| v.to_le_bytes()));
        d.extend_from_slice(texels);
        d
    }

    /// DDS: every authored level comes back (no chain made), and BGRX reads
    /// its fourth byte as alpha.
    #[test]
    fn dds_keeps_its_levels_and_reads_bgrx_alpha() {
        // Level 0: 4 BGRX texels with X = 7; level 1: one.
        let img = decode("dds", &dds((2, 2), 2, 32, &[10, 20, 30, 7].repeat(5))).expect("decodes");
        assert_eq!(img.levels.len(), 2);
        assert!(!img.needs_mips());
        assert_eq!(img.levels[0][..4], [30, 20, 10, 7]);
        assert_eq!(img.levels[1], [30, 20, 10, 7]);
    }

    /// A 24-bit DDS is read at three bytes a texel, level 0, opaque. Catches
    /// one read at four: refused as too short, or in wrong colours where its
    /// smaller levels make up the bytes.
    #[test]
    fn a_24_bit_dds_is_read_at_three_bytes_a_texel() {
        let texels = [1, 2, 3, 4, 5, 6, 7, 8, 9];
        for (mips, len) in [(1, 6), (2, 9)] {
            let img = decode("dds", &dds((2, 1), mips, 24, &texels[..len])).expect("decodes");
            assert_eq!(img.levels, [[3, 2, 1, 255, 6, 5, 4, 255]], "{mips} levels");
        }
        assert!(matches!(
            decode("dds", &dds((2, 1), 1, 24, &texels[..5])),
            Err(ImageError::Truncated)
        ));
        // A FourCC decides, whatever the fields it leaves unused hold.
        let mut dxt1 = dds((4, 4), 1, 24, &[0; 8]);
        dxt1[80..88].copy_from_slice(b"\x04\0\0\0DXT1");
        let img = decode("dds", &dxt1).expect("decodes");
        assert_eq!(img.levels[0].len(), 4 * 4 * RGBA);
    }
}
