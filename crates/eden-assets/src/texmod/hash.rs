//! The texture hash gMod matches a pack entry against, over the bytes Guild
//! Wars uploads.
//!
//! # The hash
//!
//! - The CRC-32, [`gmod_crc32`]: CRC-32/IEEE (zlib's polynomial, reflected,
//!   init `!0`) **without** the final XOR, so `!crc32fast::hash`.
//!   `"123456789"` gives `0x340BC6D9`.
//! - The CRC-64, [`gmod_crc64`]: polynomial `0x95AC9329AC4BC9B5` in the reflected
//!   (right-shifting) form, init `!0`, no final XOR. `"123456789"` gives
//!   `0xCAA717168609F281`. gMod computes it only once some loaded entry
//!   carries a hash above `0xFFFFFFFF` ([`super::table::PackList::needs_crc64`]).
//!   The table is generated here from the polynomial.
//!
//! # The bytes hashed
//!
//! The first [`hash_len`]`(bpp, w, h) = floor(bpp · w · h / 8)` bytes of
//! level 0 **as the client uploads it to Direct3D 9**, rows packed, pitch
//! ignored. For a block format the bytes are the row-of-blocks stream, so a
//! texture whose sides are not multiples of 4 hashes a prefix of its blocks.
//!
//! What the client uploads:
//!
//! | Source | Upload, level 0 | bpp |
//! |---|---|---|
//! | ATEX `DXT1` | [`AtexImage::decode_level_into`]`(0)` | 4 |
//! | ATEX `DXT2`–`DXT5` | the same | 8 |
//! | ATEX `DXTL`, `DXTN` | the same, labelled `DXT5` | 8 |
//! | ATEX `DXTA` | each 8-byte block then [`DXTA_COLOUR_HALF`], labelled `DXT5` | 8 |
//! | DDS, flat, a format with a D3D entry | the raw level-0 bytes | the format's |
//!
//! Not hashed here (`None` from [`dds_upload`]): DDS `AL 8` (the client
//! blits it to `A8L8`; not known), DDS `DXTA`/`DXTL`/`DXTN` (their D3D path is
//! not known), cube maps (the DDS parser refuses them; gMod never replaces a
//! cube either). Runtime composites need the block-domain compositor.
//!
//! Source: behaviour and interop constants read from gMod (GPL-3.0) and
//! GWToolbox++ (MIT) — no gMod code transcribed. The CRC parameters and the
//! `DXTA` colour half are interface facts; the CRC-64 table is
//! generated from its polynomial.

use std::borrow::Cow;

use crate::texture::dds::{DdsFormat, DdsImage};
use crate::texture::{AtexError, AtexImage, TextureFormat};

/// gMod's CRC-32 of `bytes`: CRC-32/IEEE with no final XOR.
#[must_use]
pub fn gmod_crc32(bytes: &[u8]) -> u32 {
    !crc32fast::hash(bytes)
}

/// The CRC-64 polynomial, in the reflected form the table shifts right by.
const CRC64_POLY: u64 = 0x95AC_9329_AC4B_C9B5;

/// One step per byte value, generated from [`CRC64_POLY`].
const CRC64_TABLE: [u64; 256] = crc64_table();

#[allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    reason = "a const table build: `i < 256` and `bit < 8` bound every step"
)]
const fn crc64_table() -> [u64; 256] {
    let mut table = [0_u64; 256];
    let mut i = 0;
    while i < 256 {
        // `i < 256`: widening a loop counter that fits a byte.
        let mut crc = i as u64;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ CRC64_POLY
            } else {
                crc >> 1
            };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

/// gMod's CRC-64 of `bytes`: `CRC64_POLY` reflected, init `!0`, no final
/// XOR.
#[must_use]
pub fn gmod_crc64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(!0_u64, |crc, &b| {
        let index = usize::from(b ^ crc.to_le_bytes()[0]);
        CRC64_TABLE.get(index).copied().unwrap_or(0) ^ (crc >> 8)
    })
}

/// The colour half the client appends to each `DXTA` block to upload it as
/// `DXT5`: endpoints `0xFFFF` and `0xFFFE`, every index 0 (white).
pub const DXTA_COLOUR_HALF: [u8; 8] = [0xFF, 0xFF, 0xFE, 0xFF, 0, 0, 0, 0];

/// Bytes of one `DXTA` block, and of one `DXT5` block.
const DXTA_BLOCK: usize = 8;
const DXT5_BLOCK: usize = 16;

/// Level 0 as the client uploads it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct UploadLevel0<'a> {
    /// The D3D format's bits per texel (4 for `DXT1`, 8 for the other block
    /// formats, the texel size otherwise).
    pub bits_per_texel: u32,
    /// Level-0 width in texels.
    pub width: u32,
    /// Level-0 height in texels.
    pub height: u32,
    /// The uploaded bytes, rows (or rows of blocks) packed.
    pub bytes: Cow<'a, [u8]>,
}

/// The bytes gMod hashes of a `w × h` level at `bpp` bits per texel:
/// `floor(bpp · w · h / 8)`, saturating.
#[must_use]
pub fn hash_len(bits_per_texel: u32, width: u32, height: u32) -> usize {
    let bits = u64::from(bits_per_texel)
        .saturating_mul(u64::from(width))
        .saturating_mul(u64::from(height));
    usize::try_from(bits >> 3).unwrap_or(usize::MAX)
}

/// A texture's hashes: always the CRC-32, the CRC-64 when asked for.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct HashTuple {
    /// [`gmod_crc32`] of the hashed bytes.
    pub crc32: u32,
    /// [`gmod_crc64`] of them, when asked for.
    pub crc64: Option<u64>,
}

impl UploadLevel0<'_> {
    /// The bytes hashed: the first [`hash_len`] of [`Self::bytes`] (all of
    /// them if the level is shorter, which no upload is).
    #[must_use]
    pub fn hashed(&self) -> &[u8] {
        let len = hash_len(self.bits_per_texel, self.width, self.height).min(self.bytes.len());
        self.bytes.get(..len).unwrap_or_default()
    }

    /// The level's hashes; the CRC-64 only `with_crc64`.
    #[must_use]
    pub fn hash(&self, with_crc64: bool) -> HashTuple {
        let bytes = self.hashed();
        HashTuple {
            crc32: gmod_crc32(bytes),
            crc64: with_crc64.then(|| gmod_crc64(bytes)),
        }
    }
}

/// The D3D bits per texel the client uploads an ATEX `format` as.
#[must_use]
pub const fn atex_upload_bits(format: TextureFormat) -> u32 {
    match format {
        TextureFormat::Dxt1 => 4,
        // `DXTA` is expanded to `DXT5`; `DXTL`/`DXTN` are labelled `DXT5`.
        _ => 8,
    }
}

/// `DXTA` level bytes as the client uploads them: each 8-byte block, then
/// [`DXTA_COLOUR_HALF`]. A trailing partial block is dropped (no decode
/// produces one).
#[must_use]
pub fn dxta_to_dxt5(level: &[u8]) -> Vec<u8> {
    let (blocks, _) = level.as_chunks::<DXTA_BLOCK>();
    let mut out = Vec::with_capacity(blocks.len().saturating_mul(DXT5_BLOCK));
    for block in blocks {
        out.extend_from_slice(block);
        out.extend_from_slice(&DXTA_COLOUR_HALF);
    }
    out
}

/// An ATEX image's level 0 as the client uploads it, decoded here.
///
/// # Errors
///
/// As [`AtexImage::decode_level_into`] (an image with no level 0).
pub fn atex_upload(image: &AtexImage<'_>) -> Result<UploadLevel0<'static>, AtexError> {
    let desc = image.desc();
    let len = usize::try_from(desc.level_bytes(0)).unwrap_or(usize::MAX);
    let mut level = vec![0_u8; len];
    image.decode_level_into(0, &mut level)?;
    let bytes = if desc.format == TextureFormat::Dxta {
        dxta_to_dxt5(&level)
    } else {
        level
    };
    Ok(UploadLevel0 {
        bits_per_texel: atex_upload_bits(desc.format),
        width: u32::from(desc.width),
        height: u32::from(desc.height),
        bytes: Cow::Owned(bytes),
    })
}

/// A flat DDS image's level 0 as the client uploads it: its own bytes,
/// borrowed. `None` for the formats whose upload is not known (see the module
/// docs).
#[must_use]
pub fn dds_upload<'a>(image: &DdsImage<'a>) -> Option<UploadLevel0<'a>> {
    match image.format {
        DdsFormat::Al8
        | DdsFormat::Block(TextureFormat::Dxta | TextureFormat::Dxtl | TextureFormat::Dxtn) => None,
        format => Some(UploadLevel0 {
            bits_per_texel: format.bits_per_texel(),
            width: image.width,
            height: image.height,
            bytes: Cow::Borrowed(image.level0),
        }),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::arithmetic_side_effects, clippy::integer_division)]
    use super::*;

    /// The CRC vectors. Fails on `crc32fast::hash` without the `!`.
    #[test]
    fn the_crcs_are_gmods() {
        assert_eq!(gmod_crc32(b"123456789"), 0x340B_C6D9);
        assert_eq!(gmod_crc32(b""), 0xFFFF_FFFF);
        assert_eq!(gmod_crc32(&[0; 8]), 0x9ADD_2096);
        assert_eq!(gmod_crc64(b"123456789"), 0xCAA7_1716_8609_F281);
        assert_eq!(gmod_crc64(b""), !0);
    }

    /// One zero `DXTA` block uploads as the `DXT5` block `00×8 FF FF FE
    /// FF 00×4`, which hashes `0x42C54799`. Fails when the colour half is
    /// dropped or altered.
    #[test]
    fn a_dxta_block_uploads_as_dxt5() {
        let up = dxta_to_dxt5(&[0; 8]);
        assert_eq!(
            up,
            [0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xFF, 0xFE, 0xFF, 0, 0, 0, 0]
        );
        let level = UploadLevel0 {
            bits_per_texel: atex_upload_bits(TextureFormat::Dxta),
            width: 4,
            height: 4,
            bytes: Cow::Owned(up),
        };
        assert_eq!(level.hash(false).crc32, 0x42C5_4799);
        assert_eq!(
            dxta_to_dxt5(&[1; 12]).len(),
            16,
            "a partial block is dropped"
        );
    }

    /// The size rule truncates: 2×2 `DXT1` hashes 2 bytes of its one
    /// 8-byte block, 6×6 `DXT1` the first 18 of 32, 4×4 `DXT5` 16.
    /// Fails when the whole block stream is hashed (GWToolbox's rule).
    #[test]
    fn the_hash_covers_bpp_times_texels() {
        let level = |bits, w, h, len| UploadLevel0 {
            bits_per_texel: bits,
            width: w,
            height: h,
            bytes: Cow::Owned(
                (0..len)
                    .map(|i| u8::try_from(i % 251).unwrap_or(0))
                    .collect(),
            ),
        };
        let two = level(4, 2, 2, 8);
        assert_eq!(two.hashed().len(), 2);
        assert_eq!(two.hash(false).crc32, gmod_crc32(&[0, 1]));
        let six = level(4, 6, 6, 32);
        assert_eq!(six.hashed().len(), 18);
        assert_ne!(six.hash(false).crc32, gmod_crc32(&six.bytes));
        assert_eq!(level(8, 4, 4, 16).hashed().len(), 16);
        assert_eq!(hash_len(32, 3, 1), 12);
        assert_eq!(
            hash_len(u32::MAX, u32::MAX, u32::MAX),
            usize::try_from(u64::MAX / 8).unwrap_or(usize::MAX),
            "saturates"
        );
        let with = two.hash(true);
        assert_eq!(with.crc64, Some(gmod_crc64(&[0, 1])));
    }

    /// `DXTL`/`DXTN` upload `decode_level_into`'s bytes unchanged, as
    /// `DXT5` (8 bpp), and a `DXTA` level is the expansion of its decode.
    /// Built from a synthetic ATEX with one literal block (sub-code 0).
    /// Fails when the bytes go through `expand_into` (RGBA).
    #[test]
    fn dxtl_and_dxtn_upload_their_decode() {
        for format in [
            TextureFormat::Dxtl,
            TextureFormat::Dxtn,
            TextureFormat::Dxta,
        ] {
            let block = usize::try_from(format.block_bytes()).unwrap_or(16);
            let bytes = atex_one_block(format, block);
            let image = AtexImage::parse(&bytes, crate::texture::DEFAULT_DIMENSION_CAP)
                .expect("a synthetic ATEX");
            let mut level = vec![0; block];
            image.decode_level_into(0, &mut level).expect("decodes");
            let up = atex_upload(&image).expect("uploads");
            assert_eq!(up.bits_per_texel, 8, "{format:?} is labelled DXT5");
            if format == TextureFormat::Dxta {
                assert_eq!(up.bytes, dxta_to_dxt5(&level));
            } else {
                assert_eq!(up.bytes, level, "{format:?}");
            }
            assert_eq!((up.width, up.height), (4, 4));
            assert_eq!(up.hashed().len(), 16);
        }
    }

    /// A 4×4 one-level ATEX of `format` whose single block is literal
    /// (level flags 0: no sub-code stage claims it): the block's words
    /// follow as the payload.
    fn atex_one_block(format: TextureFormat, block: usize) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"ATEX");
        out.extend_from_slice(&format.fourcc());
        out.extend_from_slice(&4_u16.to_le_bytes());
        out.extend_from_slice(&4_u16.to_le_bytes());
        let payload: Vec<u8> = (0..block)
            .map(|i| u8::try_from(i * 37 % 256).unwrap_or(0))
            .collect();
        // One level: its size word (counting itself and the flags), flags,
        // then the payload.
        let size = u32::try_from(payload.len() + 8).unwrap_or(0);
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&0_u32.to_le_bytes());
        out.extend_from_slice(&payload);
        out
    }
}
