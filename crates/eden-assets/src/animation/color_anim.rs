//! **Colour ramps** — the `hdr+0x50` section of an expanded `0x0FA1` skeleton,
//! which drives the submodel colour (the draw's TEXTUREFACTOR).
//!
//! The link: every material record whose word at file bytes 2..6 is non-zero takes the ramp
//! whose first word equals it, and the colour animation runs every frame. **Prop materials CAN
//! carry a colour ramp.**
//!
//! A record is `{u32 id, u32 key count n, i32 ticks[n], Color4b colours[n]}`
//! (the colours sit after the ticks). Colour bytes are `b, g, r, a`.
//!
//! # Parsing
//!
//! Minimum input: `count` 8-byte headers, each followed by `8 * n` key bytes.
//! Allocation is bounded by the section length. Truncation, or bytes left
//! over, is `None`.

use eden_core::Cursor;

/// Bytes of one record's header: the id and the key count.
const HEADER_LEN: usize = 8;

/// Bytes per key: an `i32` tick and a `Color4b`.
const KEY_LEN: usize = 8;

/// The alpha byte's index in a `b, g, r, a` colour.
const ALPHA: usize = 3;

/// One colour ramp.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ColorAnim {
    /// The id a material record names it by.
    pub id: u32,
    /// Key times, model-clock ticks (10 us), ascending.
    pub ticks: Vec<i32>,
    /// Key colours, `b, g, r, a`.
    pub colours: Vec<[u8; 4]>,
}

impl ColorAnim {
    /// The free-running phase on the global model clock `ticks`:
    /// `ticks % (last - first)`, `0` for an empty span (the colour animation).
    #[must_use]
    pub fn phase(&self, ticks: u64) -> i32 {
        let (Some(&first), Some(&last)) = (self.ticks.first(), self.ticks.last()) else {
            return 0;
        };
        u64::try_from(i64::from(last).saturating_sub(i64::from(first)))
            .ok()
            .and_then(|span| ticks.checked_rem(span))
            .and_then(|phase| i32::try_from(phase).ok())
            .unwrap_or(0)
    }

    /// The colour at ramp time `time` (the colour interpolation): the first key
    /// at or before it, the last at or after it, linear between, each byte
    /// truncated; alpha scaled by `alpha_scale`. `None` with fewer than two
    /// keys (the client requires two).
    #[must_use]
    pub fn sample(&self, time: i32, alpha_scale: f32) -> Option<[u8; 4]> {
        if self.colours.len() != self.ticks.len() {
            return None;
        }
        let (&first, &end) = (self.ticks.first()?, self.ticks.last()?);
        let last = self.ticks.len().checked_sub(1).filter(|&n| n >= 1)?;
        let (at, frac) = if time <= first {
            (0, 0.0)
        } else if time < end {
            let at = self
                .ticks
                .partition_point(|&key| key <= time)
                .saturating_sub(1);
            let (from, to) = (*self.ticks.get(at)?, *self.ticks.get(at.checked_add(1)?)?);
            let span = |a: i32, b: i32| i64::from(b).saturating_sub(i64::from(a));
            #[expect(
                clippy::cast_precision_loss,
                reason = "the client divides the tick spans as floats"
            )]
            let frac = span(from, time) as f32 / span(from, to) as f32;
            (at, frac)
        } else {
            (last.checked_sub(1)?, 1.0)
        };
        let (lo, hi) = (
            *self.colours.get(at)?,
            *self.colours.get(at.checked_add(1)?)?,
        );
        let mut out = [0_u8; 4];
        for (channel, ((byte, &from), &to)) in out.iter_mut().zip(&lo).zip(&hi).enumerate() {
            // Unfused, as the client's f32 multiply then add.
            let value = f32::from(from) + frac * (f32::from(to) - f32::from(from));
            // Only alpha carries the instance's opacity.
            let value = if channel == ALPHA {
                alpha_scale * value
            } else {
                value
            };
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "the client truncates each byte; the lerp stays in 0..=255"
            )]
            {
                *byte = value as u8;
            }
        }
        Some(out)
    }
}

/// The model's colour ramps from its expanded `0x0FA1` skeleton; `None` when
/// the skeleton will not walk or the section will not decode.
#[must_use]
pub fn read_color_anims(fa1: &[u8]) -> Option<Vec<ColorAnim>> {
    let (count, bytes) = super::merge::color_anim_section(fa1)?;
    parse_section(count, bytes)
}

/// Decodes `count` records from `bytes`.
fn parse_section(count: usize, bytes: &[u8]) -> Option<Vec<ColorAnim>> {
    let mut cur = Cursor::new(bytes);
    let n = cur.bounded_count(count, HEADER_LEN).ok()?;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let id = cur.u32_le().ok()?;
        let keys = usize::try_from(cur.u32_le().ok()?).ok()?;
        let keys = cur.bounded_count(keys, KEY_LEN).ok()?;
        let ticks = (0..keys)
            .map(|_| cur.i32_le().ok())
            .collect::<Option<Vec<_>>>()?;
        let colours = (0..keys)
            .map(|_| {
                let b = cur.take(4).ok()?;
                Some([*b.first()?, *b.get(1)?, *b.get(2)?, *b.get(3)?])
            })
            .collect::<Option<Vec<_>>>()?;
        out.push(ColorAnim { id, ticks, colours });
    }
    cur.is_empty().then_some(out)
}

#[cfg(test)]
mod tests;
