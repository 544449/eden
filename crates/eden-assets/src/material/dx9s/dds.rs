//! A `DDS ` texture's level 0 as straight `R8G8B8A8`: the container some
//! `DX9S` materials name for a sampler (e.g. `208686`, a 128×128
//! `A8R8G8B8` lookup on map 214476's plants) where every other material names
//! an `ATEX`.
//!
//! Microsoft's published `DDS_HEADER`: `height` +12, `width` +16, the pixel
//! format at +76 (`flags` +80, `fourCC` +84, `bitCount` +88, masks
//! +92..+104); data at +128.

use crate::texture::dds::level_count;
use crate::texture::{TextureFormat, expand_into, rgba8_len};

/// The container's magic.
pub const DDS_MAGIC: &[u8; 4] = b"DDS ";
/// The pixel data's offset.
const DATA: usize = 128;
/// `DDPF_FOURCC` / `DDPF_ALPHAPIXELS`.
const DDPF_FOURCC: u32 = 0x4;
const DDPF_ALPHAPIXELS: u32 = 0x1;
/// The largest side read.
const MAX_SIDE: u32 = 8192;
const HEIGHT_AT: usize = 12;
const WIDTH_AT: usize = 16;
const PF_FLAGS_AT: usize = 80;
const FOURCC_AT: usize = 84;
const BITS_AT: usize = 88;
const MASKS_AT: [usize; 4] = [92, 96, 100, 104];

/// Level 0 of a `DDS ` file: `(width, height, R8G8B8A8 texels)`; `None` for
/// anything else or a format it does not read (a compressed `fourCC` other
/// than the `DXTn` [`TextureFormat::from_fourcc`] knows, a bit count other than
/// 8/16/24/32).
#[must_use]
pub fn decode_level0(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if bytes.get(..4)? != DDS_MAGIC {
        return None;
    }
    let height = u32_at(bytes, HEIGHT_AT)?;
    let width = u32_at(bytes, WIDTH_AT)?;
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return None;
    }
    let rgba = decode_surface(bytes, bytes.get(DATA..)?, width, height)?;
    Some((width, height, rgba))
}

/// `DDS_HEADER.caps2` (+112): a cube map, and its six faces present — the
/// client's own test.
const CAPS2_AT: usize = 112;
const CAPS2_CUBEMAP: u32 = 0x200;
const CAPS2_ALL_FACES: u32 = 0xFC00;
/// `DDS_HEADER.flags` (+8) `DDSD_MIPMAPCOUNT` and the count (+28).
const FLAGS_AT: usize = 8;
const DDSD_MIPMAPCOUNT: u32 = 0x2_0000;
const MIP_COUNT_AT: usize = 28;
/// A cube map's faces, in the file's (and D3D's) order: +X, -X, +Y, -Y, +Z, -Z.
pub const CUBE_FACES: usize = 6;

/// Level 0 of each face of a `DDS ` cube map: `(side, height, six R8G8B8A8
/// faces)`; `None` for anything that is not a six-face cube or a format
/// [`decode_level0`] does not read. A model layer the client loads as a cube
/// (texture flag `0x80`) reads only this container.
#[must_use]
pub fn decode_cube_level0(bytes: &[u8]) -> Option<(u32, u32, Vec<Vec<u8>>)> {
    if bytes.get(..4)? != DDS_MAGIC {
        return None;
    }
    let caps2 = u32_at(bytes, CAPS2_AT)?;
    if caps2 & CAPS2_CUBEMAP == 0 || caps2 & CAPS2_ALL_FACES != CAPS2_ALL_FACES {
        return None;
    }
    let height = u32_at(bytes, HEIGHT_AT)?;
    let width = u32_at(bytes, WIDTH_AT)?;
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return None;
    }
    // The declared count is clamped to the full chain for the sides, so a
    // hostile count cannot overflow the shift below or loop for billions.
    let levels = if u32_at(bytes, FLAGS_AT)? & DDSD_MIPMAPCOUNT == 0 {
        1
    } else {
        u32_at(bytes, MIP_COUNT_AT)?
            .max(1)
            .min(level_count(width, height))
    };
    // One face is its whole chain; the next face follows it.
    let face_bytes = (0..levels).try_fold(0_usize, |sum, level| {
        let (w, h) = ((width >> level).max(1), (height >> level).max(1));
        sum.checked_add(surface_bytes(bytes, w, h)?)
    })?;
    let data = bytes.get(DATA..)?;
    let faces = (0..CUBE_FACES)
        .map(|face| {
            let start = face.checked_mul(face_bytes)?;
            decode_surface(bytes, data.get(start..)?, width, height)
        })
        .collect::<Option<Vec<_>>>()?;
    Some((width, height, faces))
}

/// Bytes one `w`x`h` surface of `header`'s format occupies: block-aligned
/// for a `DXTn` `fourCC`, `w * h * bytes per texel` otherwise.
fn surface_bytes(header: &[u8], w: u32, h: u32) -> Option<usize> {
    let blocks = |side: u32| usize::try_from(side.div_ceil(4)).ok();
    if u32_at(header, PF_FLAGS_AT)? & DDPF_FOURCC != 0 {
        let format = TextureFormat::from_fourcc(u32_at(header, FOURCC_AT)?.to_le_bytes())?;
        let block = usize::try_from(format.block_bytes()).ok()?;
        return blocks(w)?.checked_mul(blocks(h)?)?.checked_mul(block);
    }
    let texels = usize::try_from(w)
        .ok()?
        .checked_mul(usize::try_from(h).ok()?)?;
    texels.checked_mul(bytes_per_texel(header)?)
}

/// An uncompressed surface's bytes per texel (8/16/24/32-bit counts only).
fn bytes_per_texel(header: &[u8]) -> Option<usize> {
    match u32_at(header, BITS_AT)? {
        32 => Some(4),
        24 => Some(3),
        16 => Some(2),
        8 => Some(1),
        _ => None,
    }
}

/// One `width`x`height` surface at the start of `data`, in `header`'s pixel
/// format, as straight `R8G8B8A8`.
fn decode_surface(header: &[u8], data: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let pf_flags = u32_at(header, PF_FLAGS_AT)?;
    let mut rgba = vec![0u8; rgba8_len(width, height)?];
    if pf_flags & DDPF_FOURCC != 0 {
        let format = TextureFormat::from_fourcc(u32_at(header, FOURCC_AT)?.to_le_bytes())?;
        expand_into(format, width, height, data, &mut rgba).ok()?;
        return Some(rgba);
    }
    let bytes_pp = bytes_per_texel(header)?;
    let [red, green, blue, alpha] = MASKS_AT.map(|at| u32_at(header, at));
    let (red, green, blue, alpha) = (red?, green?, blue?, alpha?);
    let has_alpha = pf_flags & DDPF_ALPHAPIXELS != 0 && alpha != 0;
    for (i, px) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let at = i.checked_mul(bytes_pp)?;
        let raw = data.get(at..at.checked_add(bytes_pp)?)?;
        let v = raw
            .iter()
            .rev()
            .fold(0u32, |acc, b| acc.wrapping_shl(8) | u32::from(*b));
        px.copy_from_slice(&[
            channel(v, red),
            channel(v, green),
            channel(v, blue),
            if has_alpha {
                channel(v, alpha)
            } else {
                u8::MAX
            },
        ]);
    }
    Some(rgba)
}

/// `v`'s field under `mask`, scaled to `0..=255`.
fn channel(v: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max = u64::from(mask >> shift);
    let x = u64::from((v & mask) >> shift);
    let scaled = x
        .saturating_mul(u64::from(u8::MAX))
        .checked_div(max)
        .unwrap_or(0);
    u8::try_from(scaled).unwrap_or(u8::MAX)
}

/// `DDPF_BUMPDUDV`: the texels are signed du/dv pairs (`V8U8`, ...), two's
/// complement bytes; [`decode_level0`] hands them over raw.
const DDPF_BUMPDUDV: u32 = 0x8_0000;

/// Whether a `DDS ` file's pixel format is a signed du/dv one
/// (`DDPF_BUMPDUDV`), whose [`decode_level0`] channels are two's complement
/// bytes rather than unsigned values.
#[must_use]
pub fn is_bump_dudv(bytes: &[u8]) -> bool {
    bytes.get(..4) == Some(DDS_MAGIC.as_slice())
        && u32_at(bytes, PF_FLAGS_AT).is_some_and(|f| f & DDPF_BUMPDUDV != 0)
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let s: [u8; 4] = bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_le_bytes(s))
}

#[cfg(test)]
mod tests {
    use super::{DDPF_BUMPDUDV, DDS_MAGIC, PF_FLAGS_AT, is_bump_dudv};

    /// A 128-byte `DDS ` header with pixel-format flags `flags`.
    fn header(flags: u32) -> Vec<u8> {
        let mut bytes = vec![0u8; 128];
        bytes[..4].copy_from_slice(DDS_MAGIC);
        bytes[PF_FLAGS_AT..PF_FLAGS_AT + 4].copy_from_slice(&flags.to_le_bytes());
        bytes
    }

    /// A `DDPF_BUMPDUDV` file (the water's `V8U8` perturbation)
    /// is told apart from an unsigned one, and a non-`DDS` buffer is not one.
    /// **Fails if** the flag is misread (the water's du/dv decoded unsigned:
    /// blocky waves).
    #[test]
    fn a_signed_dudv_dds_is_told_apart() {
        assert!(is_bump_dudv(&header(DDPF_BUMPDUDV)));
        assert!(!is_bump_dudv(&header(0x41)), "A8R8G8B8: RGB | ALPHAPIXELS");
        assert!(!is_bump_dudv(b"ATEX"));
    }

    /// A cube map whose header claims `u32::MAX` mip levels is read over its
    /// real chain (4x4: 3 levels) and returns at once with each face at the
    /// right offset. **Fails if** the declared count is looped over unclamped
    /// (a shift overflow panic, or a loop of about 4·10⁹ steps).
    #[test]
    fn a_cube_mip_count_of_u32_max_is_clamped_to_the_chain() {
        use super::{
            BITS_AT, CAPS2_ALL_FACES, CAPS2_AT, CAPS2_CUBEMAP, CUBE_FACES, DDSD_MIPMAPCOUNT,
            FLAGS_AT, HEIGHT_AT, MASKS_AT, MIP_COUNT_AT, WIDTH_AT, decode_cube_level0,
        };
        // A8R8G8B8: RGB | ALPHAPIXELS.
        let mut bytes = header(0x41);
        let mut put = |at: usize, v: u32| bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(FLAGS_AT, DDSD_MIPMAPCOUNT);
        put(HEIGHT_AT, 4);
        put(WIDTH_AT, 4);
        put(MIP_COUNT_AT, u32::MAX);
        put(BITS_AT, 32);
        let masks = [0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0xff00_0000];
        for (at, mask) in MASKS_AT.into_iter().zip(masks) {
            put(at, mask);
        }
        put(CAPS2_AT, CAPS2_CUBEMAP | CAPS2_ALL_FACES);
        // One face's chain: 4x4 + 2x2 + 1x1 texels of 4 bytes; face `i` holds byte `i`.
        let face_bytes = (16 + 4 + 1) * 4;
        for face in 0..CUBE_FACES {
            bytes.extend(std::iter::repeat_n(u8::try_from(face).unwrap(), face_bytes));
        }
        let (width, height, faces) = decode_cube_level0(&bytes).expect("a valid cube");
        assert_eq!((width, height, faces.len()), (4, 4, CUBE_FACES));
        assert_eq!(
            faces[5][0], 5,
            "the last face starts after five whole chains"
        );
    }
}
