//! Locations (`baseId 10`): the stage-1 chunk to its stage-2 form.
//!
//! Each point grows from 11 bytes to 16: two bytes are dequantised to `f32`.
//!
//! # Precision
//!
//! One rounding of an exact product: the `f64` product rounded once.

use thiserror::Error;

use super::Records;

/// The chunk's signature.
const SIGNATURE: u32 = 0x0909_23F8;
/// The word after the signature; anything else refuses the chunk.
const SECOND_WORD: u32 = 0;
/// The terminator tag.
const TAG_END: u8 = 0xFF;
/// Tags below this carry points.
const POINT_TAGS: u8 = 2;
/// Bytes of the header: the signature and the second word.
const HEADER_LEN: usize = 8;
/// Bytes of a point list's `u16` count.
const COUNT_LEN: usize = 2;
/// Bytes of a point's `f32 x, f32 y`, copied by bits.
const XY_LEN: usize = 8;
/// Bytes of one stage-1 point: `f32 x, f32 y, u8 a, u16 b`.
const POINT_IN_LEN: usize = 11;
/// Bytes of one stage-2 point: `f32 x, f32 y, f32 b', f32 a'`.
const POINT_OUT_LEN: usize = 16;
/// `b`'s scale, `65535 / 65536` (`f32` bits `0x3F7FFF00`).
const B_SCALE: f32 = f32::from_bits(0x3F7F_FF00);
/// `a`'s scale, `f32(π / 128)` (`f32` bits `0x3CC90FDB`).
const A_SCALE: f32 = f32::from_bits(0x3CC9_0FDB);

/// Why the locations chunk did not bloat.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Error)]
#[non_exhaustive]
pub enum LocationsBloatError {
    /// The 8-byte header is short or not `0x090923F8, 0`.
    #[error("the locations header is not 0x090923F8 / 0")]
    Header,
    /// The chunk ended where a tag or a point list was due.
    #[error("the locations chunk ends early")]
    Truncated,
    /// A tag in `2..=0xFE`.
    #[error("locations tag {tag:#04x} is neither a point list nor the terminator")]
    Tag {
        /// The tag.
        tag: u8,
    },
}

/// `f32(u * scale)`, the product of two exact values rounded once.
#[allow(clippy::cast_possible_truncation, reason = "the client stores an f32")]
fn dequantise(u: u16, scale: f32) -> f32 {
    (f64::from(u) * f64::from(scale)) as f32
}

/// The stage-1 locations `data` to its stage-2 form.
pub(super) fn bloat_locations(data: &[u8], out: &mut Records) -> Result<(), LocationsBloatError> {
    let (header, mut rest) = data
        .split_at_checked(HEADER_LEN)
        .ok_or(LocationsBloatError::Header)?;
    if header != [SIGNATURE.to_le_bytes(), SECOND_WORD.to_le_bytes()].concat() {
        return Err(LocationsBloatError::Header);
    }
    out.raw(header);
    loop {
        let (&tag, after) = rest.split_first().ok_or(LocationsBloatError::Truncated)?;
        rest = after;
        if tag == TAG_END {
            out.record(TAG_END, &[]);
            return Ok(());
        }
        if tag >= POINT_TAGS {
            return Err(LocationsBloatError::Tag { tag });
        }
        let (count, after) = rest
            .split_first_chunk::<COUNT_LEN>()
            .ok_or(LocationsBloatError::Truncated)?;
        rest = after;
        let n = usize::from(u16::from_le_bytes(*count));
        let len = n
            .checked_mul(POINT_IN_LEN)
            .ok_or(LocationsBloatError::Truncated)?;
        let points = rest.get(..len).ok_or(LocationsBloatError::Truncated)?;
        rest = rest.get(len..).unwrap_or_default();
        let mut payload =
            Vec::with_capacity(n.saturating_mul(POINT_OUT_LEN).saturating_add(COUNT_LEN));
        payload.extend_from_slice(count);
        for point in points.as_chunks::<POINT_IN_LEN>().0 {
            let (xy, ab) = point.split_at(XY_LEN);
            let (a, b) = ab.split_first().unwrap_or((&0, &[]));
            let a = u16::from(*a);
            let b = u16::from_le_bytes(b.try_into().unwrap_or_default());
            payload.extend_from_slice(xy);
            payload.extend_from_slice(&dequantise(b, B_SCALE).to_le_bytes());
            payload.extend_from_slice(&dequantise(a, A_SCALE).to_le_bytes());
        }
        out.record(tag, &payload);
    }
}
