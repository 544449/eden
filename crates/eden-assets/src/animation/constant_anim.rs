//! **Shader-constant tracks** — the float, byte and four-float sections of an
//! expanded `0x0FA1` skeleton, and how one is evaluated into a material
//! constant's four floats. The colour section is [`super::color_anim`].
//!
//! A record is `{u32 id, u32 key count n, i32 ticks[n], values[n]}`, the values
//! after the ticks (`f32`, `u8` or `[f32; 4]`); evaluating requires at least two
//! keys and strictly increasing times; the time at or before the first key is
//! the first value, at or after the last the last, linear between. A float is
//! replicated to all four components; a byte is lerped, truncated, `/255` and
//! replicated. A material constant links to the track whose `id` equals its
//! record's second word, in the table its flags pick ([`ConstantTrack`]).
//! # Parsing
//!
//! Minimum input: an expanded `0x0FA1` the partial-skeleton walk accepts
//! (`merge::read_partial`): the `0x58`-byte header with every count zero is
//! one, and reads as no tracks. Each record is at least its 8-byte header.
//!
//! Maximum allocation: a section's record count and each record's key count
//! pass `Cursor::bounded_count` against the section's bytes before anything
//! is reserved. The record list is reserved exactly; a record's ticks and
//! values are `collect`ed and may grow to twice their length, so a key holds
//! at most twice the bytes it reads. The largest ratio is an empty record:
//! one [`Track`] (`id` and two `Vec` headers, at most 56 bytes) per 8-byte
//! header, so at most 7x the section.
//!
//! Truncation, unknown version, invalid offset: the sections carry no
//! version word and no offsets; the walk locates each one from the header's
//! counts and must land exactly on the chunk's end. A truncated chunk, a
//! count that overruns it, or bytes left over fail the walk, and
//! [`read_constant_tracks`] is `None`.

use eden_core::Cursor;

use super::color_anim::{ColorAnim, read_color_anims};

/// Bytes of one record's header: the id and the key count.
const HEADER_LEN: usize = 8;
/// Bytes of one key time.
const TICK_LEN: usize = 4;
/// Components of a four-float value.
const COORD4F: usize = 4;
/// A byte or colour channel's full scale.
const CHANNEL_MAX: f32 = 255.0;

/// A material constant record's flag bits.
pub const CONSTANT_SEQUENCE_TIME: u32 = 0x1;
/// Bit 1: a scalar track (float, or byte with bit 2).
pub const CONSTANT_SCALAR: u32 = 0x2;
/// Bit 2: a colour track (byte, with bit 1).
pub const CONSTANT_COLOUR: u32 = 0x4;

/// One keyed track: an id and its keys.
#[derive(Clone, PartialEq, Debug)]
pub struct Track<T> {
    /// The id a constant record names it by.
    pub id: u32,
    /// Key times, model-clock ticks, ascending.
    pub ticks: Vec<i32>,
    /// Key values.
    pub values: Vec<T>,
}

/// A skeleton's shader-constant tracks, by kind.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct ConstantTracks {
    /// Colour ramps (bytes `b, g, r, a`).
    pub colours: Vec<ColorAnim>,
    /// Scalars.
    pub floats: Vec<Track<f32>>,
    /// Bytes.
    pub bytes: Vec<Track<u8>>,
    /// Four-float tracks.
    pub coord4fs: Vec<Track<[f32; 4]>>,
}

/// Which table a constant record's flags pick.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConstantTrack {
    /// Neither bit: a four-float track, component by component.
    Coord4f,
    /// Bit 2 alone: a colour ramp, each byte `/255` as `r, g, b, a`.
    Colour,
    /// Bit 1 alone: a float, replicated.
    Float,
    /// Bits 1 and 2: a byte, `/255`, replicated.
    Byte,
}

impl ConstantTrack {
    /// The table `flags` pick.
    #[must_use]
    pub const fn of(flags: u32) -> Self {
        match (flags & CONSTANT_SCALAR != 0, flags & CONSTANT_COLOUR != 0) {
            (false, false) => Self::Coord4f,
            (false, true) => Self::Colour,
            (true, false) => Self::Float,
            (true, true) => Self::Byte,
        }
    }
}

impl ConstantTracks {
    /// The track a constant record (`flags`, `id`) links to, as its 0-based
    /// index in that table; `None`: no track (the constant is zero).
    #[must_use]
    pub fn link(&self, flags: u32, id: u32) -> Option<usize> {
        match ConstantTrack::of(flags) {
            ConstantTrack::Coord4f => self.coord4fs.iter().position(|t| t.id == id),
            ConstantTrack::Colour => self.colours.iter().position(|t| t.id == id),
            ConstantTrack::Float => self.floats.iter().position(|t| t.id == id),
            ConstantTrack::Byte => self.bytes.iter().position(|t| t.id == id),
        }
    }

    /// The constant's value: the linked track (`flags`, `index`) at the
    /// free-running global clock `global` (`ticks % (last - first)`), or at
    /// `sequence` when `flags` has [`CONSTANT_SEQUENCE_TIME`]. `None` for a
    /// track that will not evaluate (fewer than two keys).
    #[must_use]
    pub fn value(&self, flags: u32, index: usize, global: u64, sequence: i32) -> Option<[f32; 4]> {
        let time = |ticks: &[i32]| {
            if flags & CONSTANT_SEQUENCE_TIME != 0 {
                sequence
            } else {
                free_running(ticks, global)
            }
        };
        match ConstantTrack::of(flags) {
            ConstantTrack::Coord4f => {
                let track = self.coord4fs.get(index)?;
                let (lo, frac) = key_at(&track.ticks, time(&track.ticks))?;
                let a = track.values.get(lo)?;
                let b = track.values.get(lo.checked_add(1)?)?;
                let mut out = [0.0; COORD4F];
                for ((o, &x), &y) in out.iter_mut().zip(a).zip(b) {
                    *o = x + frac * (y - x);
                }
                Some(out)
            }
            ConstantTrack::Colour => {
                let track = self.colours.get(index)?;
                let [b, g, r, a] = track.sample(time(&track.ticks), 1.0)?;
                Some([r, g, b, a].map(|c| f32::from(c) / CHANNEL_MAX))
            }
            ConstantTrack::Float => {
                let track = self.floats.get(index)?;
                let (lo, frac) = key_at(&track.ticks, time(&track.ticks))?;
                let (a, b) = (track.values.get(lo)?, track.values.get(lo.checked_add(1)?)?);
                Some([(b - a) * frac + a; 4])
            }
            ConstantTrack::Byte => {
                let track = self.bytes.get(index)?;
                let (lo, frac) = key_at(&track.ticks, time(&track.ticks))?;
                let a = f32::from(*track.values.get(lo)?);
                let b = f32::from(*track.values.get(lo.checked_add(1)?)?);
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "the client truncates the lerp to an integer"
                )]
                let byte = (frac * (b - a) + a) as u32;
                #[expect(clippy::cast_precision_loss, reason = "a byte's range")]
                Some([byte as f32 / CHANNEL_MAX; 4])
            }
        }
    }
}

/// `ticks % (last - first)`, `0` for an empty span.
fn free_running(ticks: &[i32], global: u64) -> i32 {
    let (Some(&first), Some(&last)) = (ticks.first(), ticks.last()) else {
        return 0;
    };
    u64::try_from(i64::from(last).saturating_sub(i64::from(first)))
        .ok()
        .and_then(|span| global.checked_rem(span))
        .and_then(|phase| i32::try_from(phase).ok())
        .unwrap_or(0)
}

/// The key pair and fraction at `time`: `(0, 0)` at or before the first
/// key, `(n - 2, 1)` at or after the last, else the binary search's pair.
/// `None` with fewer than two keys or a non-increasing pair.
fn key_at(ticks: &[i32], time: i32) -> Option<(usize, f32)> {
    let n = ticks.len();
    if n < 2 {
        return None;
    }
    let first = *ticks.first()?;
    if time <= first {
        return Some((0, 0.0));
    }
    let last = n.checked_sub(1)?;
    if time >= *ticks.get(last)? {
        return Some((n.checked_sub(2)?, 1.0));
    }
    let lo = ticks.partition_point(|&t| t <= time).checked_sub(1)?;
    let (a, b) = (*ticks.get(lo)?, *ticks.get(lo.checked_add(1)?)?);
    if b <= a {
        return None;
    }
    #[expect(clippy::cast_precision_loss, reason = "the client divides as float")]
    let frac = time.saturating_sub(a) as f32 / b.saturating_sub(a) as f32;
    Some((lo, frac))
}

/// The skeleton's shader-constant tracks from its expanded `0x0FA1`; `None`
/// when the walk or a section will not decode.
#[must_use]
pub fn read_constant_tracks(fa1: &[u8]) -> Option<ConstantTracks> {
    let [(nf, floats), (nb, bytes), (nc, coord4fs)] = super::merge::constant_anim_sections(fa1)?;
    Some(ConstantTracks {
        colours: read_color_anims(fa1)?,
        floats: parse(nf, floats, 4, |b| {
            Some(f32::from_le_bytes(b.try_into().ok()?))
        })?,
        bytes: parse(nb, bytes, 1, |b| b.first().copied())?,
        coord4fs: parse(nc, coord4fs, COORD4F * 4, |b| {
            let mut out = [0.0; COORD4F];
            for (o, c) in out.iter_mut().zip(b.as_chunks::<4>().0.iter()) {
                *o = f32::from_le_bytes(*c);
            }
            Some(out)
        })?,
    })
}

/// `count` records of `{id, n, ticks[n], values[n]}`, each value
/// `value_len` bytes read by `read`; the bytes must be used exactly.
fn parse<T>(
    count: usize,
    bytes: &[u8],
    value_len: usize,
    read: impl Fn(&[u8]) -> Option<T>,
) -> Option<Vec<Track<T>>> {
    let mut cur = Cursor::new(bytes);
    let n = cur.bounded_count(count, HEADER_LEN).ok()?;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let id = cur.u32_le().ok()?;
        let keys = usize::try_from(cur.u32_le().ok()?).ok()?;
        let keys = cur
            .bounded_count(keys, TICK_LEN.checked_add(value_len)?)
            .ok()?;
        let ticks = (0..keys)
            .map(|_| cur.i32_le().ok())
            .collect::<Option<Vec<_>>>()?;
        let values = (0..keys)
            .map(|_| read(cur.take(value_len).ok()?))
            .collect::<Option<Vec<_>>>()?;
        out.push(Track { id, ticks, values });
    }
    cur.is_empty().then_some(out)
}

#[cfg(test)]
mod tests;
