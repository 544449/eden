//! **Model light animation** (the light-animation record): the variable-length
//! table the geometry header's `+0x50` count precedes, and its sampling every
//! frame.
//!
//! A model's own lights ([`super::lights`]) are created once from their static
//! records. This table then re-colours them per frame: each record names one
//! light and carries up to four keyframed tracks (colour, intensity, and the
//! two attenuation floats). A track with no keys leaves that field at the
//! light's static record value.
//!
//! # The layout, byte for byte
//!
//! | offset | width | field |
//! |---|---|---|
//! | `+0x00` | `u32` | light id, **1-based** (`index = id - 1`) |
//! | `+0x04` | `u32` | not read by the animation; carried raw |
//! | `+0x08` | `u32` | colour key count `n0` |
//! | `+0x0C` | `u32` | intensity key count `n1` |
//! | `+0x10` | `u32` | near (first attenuation float) key count `n2` |
//! | `+0x14` | `u32` | far (second attenuation float) key count `n3` |
//! | `+0x18` | | colour: `f32 times[n0]`, then `u8 colour[n0][3]` |
//! | | | intensity: `f32 times[n1]`, then `f32 values[n1]` |
//! | | | near: `f32 times[n2]`, then `f32 values[n2]` |
//! | | | far: `f32 times[n3]`, then `f32 values[n3]` |
//!
//! **The times are `f32` seconds in the file and `i32` ticks at run time**
//! (`seconds * 100000.0`, truncated and saturated: the sequence clock's unit).
//! [`Track::times`] holds the converted ticks.
//!
//! The key data starts at `+0x18`, in the order above, and is
//! `(n1 + n2 + n3) * 8 + n0 * 7` bytes long. The colour bytes keep the static
//! record's byte order (`+0x01..+0x03`, B, G, R:
//! [`super::ModelLight::colour`]).
//!
//! # The sampling ([`LightAnim::apply`], [`Track`])
//!
//! It runs with the instance's own sequence time. For each record, in table
//! order:
//!
//! 1. Start from static light record `id - 1`: colour, intensity, near `+0x08`,
//!    far `+0x0C`.
//! 2. Each track with keys replaces its field. **No looping inside**: a time at
//!    or before the first key holds the first key, at or after the last key
//!    holds the last; between, the bracketing pair is interpolated linearly
//!    with `(t - t0) / (t1 - t0)` in `f32`. Colour lerps per byte,
//!    `(b1 - b0) * f + b0`, truncated.
//! 3. Colour and intensity are always set; the attenuation **only when
//!    `far != 0.0`**, so a frame whose far samples to `0.0` leaves the light's
//!    previous attenuation in place. [`LightState`] carries that state.
//!
//! Looping lives in the clock the caller passes, not here.
//!
//! # Bad input
//!
//! Retail data holds no light id outside the table, no track with fewer than
//! two keys and no key times that fail to increase. Eden refuses none of them
//! at parse time (the layout is still well-formed); at sample time a record
//! naming light `0` or a light past the table is skipped, a one-key track holds
//! its key, and a non-increasing pair holds its lower key.
//!
//! # Parser obligations
//!
//! * **Minimum valid input.** Zero bytes for a count of `0`; otherwise
//!   `0x18` bytes per record plus its key data.
//! * **Maximum induced allocation.** The count is a `u16`, checked with
//!   [`eden_core::Cursor::bounded_count`] against the bytes remaining at
//!   `0x18` per record before the `Vec` is sized. Each record's key data is
//!   sized with checked 64-bit arithmetic and must fit the bytes remaining
//!   before any track is allocated, so every decoded key is backed by at least
//!   7 input bytes and decodes to at most 8 (a time plus a value; 4 + 3 for
//!   colour). Decoded size is therefore at most about `input + 4 Vec headers
//!   (96 B) per 24-byte record`: under 5x the chunk.
//! * **Truncation** is [`MaterialError::Cursor`]; a size that overflows is
//!   [`MaterialError::SectionSizeOverflow`]. Nothing partial is returned.
//! * **Unknown version / invalid offset**: none here. The version is gated by
//!   the geometry header; the table is positional, with no offsets.

use eden_core::Cursor;

use super::{MaterialError, ModelLight};

/// The fixed head of one record: id, a word the animation does not read, and
/// the four key counts.
pub const LIGHT_ANIM_HEADER_LEN: usize = 0x18;

/// Bytes per colour key: an `f32` time and three colour bytes.
const COLOUR_KEY_LEN: u64 = 7;

/// Bytes per float key: an `f32` time and an `f32`.
const FLOAT_KEY_LEN: u64 = 8;

/// One keyframed track: strictly increasing `i32` times (in retail data) and
/// one value per time.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Track<T> {
    /// Key times, in model ticks (the sequence clock's unit).
    pub times: Vec<i32>,
    /// One value per time.
    pub values: Vec<T>,
}

impl<T: Copy> Track<T> {
    /// The value at `t`, or `None` for a track with no keys (the field keeps
    /// its static value). `lerp(v0, v1, f)` interpolates.
    ///
    /// `t <= times[0]` holds key 0; `t >= times[n-1]` holds the last key;
    /// otherwise a binary search narrows `[lo, hi]` until they are adjacent and
    /// `f = (t - t0) / (t1 - t0)`.
    #[expect(
        clippy::arithmetic_side_effects,
        clippy::integer_division,
        reason = "n >= 2 past the early return; the search keeps lo < hi <= n - 1"
    )]
    pub fn sample(&self, t: i32, lerp: impl Fn(T, T, f32) -> T) -> Option<T> {
        let first = *self.values.first()?;
        let n = self.times.len().min(self.values.len());
        // Interpolation needs two keys or more; a one-key track holds.
        if n < 2 {
            return Some(first);
        }
        let times = self.times.get(..n)?;
        let (lo, f) = if t <= *times.first()? {
            (0, 0.0)
        } else if t >= *times.get(n - 1)? {
            (n - 2, 1.0)
        } else {
            let (mut lo, mut hi) = (0usize, n - 1);
            loop {
                let mid = lo + (hi - lo) / 2;
                if *times.get(mid)? > t {
                    hi = mid;
                } else {
                    lo = mid;
                }
                if hi - lo <= 1 {
                    break;
                }
            }
            let (t0, t1) = (*times.get(lo)?, *times.get(lo + 1)?);
            // A flat or falling pair holds its lower key rather than dividing
            // by zero.
            let f = if t1 > t0 {
                #[expect(clippy::cast_precision_loss, reason = "the client's f32 convert")]
                let f = t.wrapping_sub(t0) as f32 / t1.wrapping_sub(t0) as f32;
                f
            } else {
                0.0
            };
            (lo, f)
        };
        let v0 = *self.values.get(lo)?;
        let v1 = *self.values.get(lo + 1)?;
        Some(lerp(v0, v1, f))
    }
}

/// `(v1 - v0) * f + v0`, in that operand order.
#[must_use]
pub fn lerp_f32(v0: f32, v1: f32, f: f32) -> f32 {
    // Two roundings, multiply then add: not `mul_add`.
    (v1 - v0) * f + v0
}

/// Per byte, `(b1 - b0) * f + b0`, truncated (unsigned, saturating) and
/// stored as a byte.
#[must_use]
pub fn lerp_colour(c0: [u8; 3], c1: [u8; 3], f: f32) -> [u8; 3] {
    let mut out = [0u8; 3];
    for ((o, b0), b1) in out.iter_mut().zip(c0).zip(c1) {
        #[expect(
            clippy::arithmetic_side_effects,
            reason = "two bytes in i16: -255..=255"
        )]
        let v = f32::from(i16::from(b1) - i16::from(b0)) * f + f32::from(b0);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the client's saturating unsigned convert, then a byte store"
        )]
        let byte = v as u32 as u8;
        *o = byte;
    }
    out
}

/// One light-animation record, decoded.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct LightAnim {
    /// `+0x00`: the light it drives, 1-based.
    pub light_id: u32,
    /// `+0x04`: not read by the animation. Carried raw.
    pub unread_04: u32,
    /// Colour keys, record byte order (B, G, R).
    pub colour: Track<[u8; 3]>,
    /// Intensity keys.
    pub intensity: Track<f32>,
    /// First attenuation float (`+0x08` of the light record).
    pub near: Track<f32>,
    /// Second attenuation float (`+0x0C`); `0.0` skips the setter.
    pub far: Track<f32>,
}

/// One model light as it stands after a frame's animation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightState {
    /// Colour bytes, record order (B, G, R).
    pub colour: [u8; 3],
    /// Intensity (the colour's scale).
    pub intensity: f32,
    /// `(near, far)` last set, or `None` while the light keeps the unbounded
    /// `+INF` it starts with.
    pub attenuation: Option<[f32; 2]>,
}

impl LightState {
    /// The light as the model build creates it from its static record.
    #[must_use]
    pub fn at_rest(light: &ModelLight) -> Self {
        Self {
            colour: light.colour,
            intensity: light.intensity,
            attenuation: light.attenuation,
        }
    }
}

impl LightAnim {
    /// The index of the light it drives, or `None` for an id outside the table
    /// (`0`, or past `light_count`).
    #[must_use]
    pub fn light_index(&self, light_count: usize) -> Option<usize> {
        let index = usize::try_from(self.light_id.checked_sub(1)?).ok()?;
        (index < light_count).then_some(index)
    }

    /// One record's step at sequence time `t`: samples each track over the
    /// static `light` and updates `state`.
    pub fn apply(&self, light: &ModelLight, t: i32, state: &mut LightState) {
        // The record's `+0x08`/`+0x0C`. A record with far `0.0` is `None`
        // and its near is not carried by `ModelLight`; it would matter only
        // if a far track then set the attenuation with no near keys, and no
        // retail record is unbounded (`super::lights`, 47 of 47).
        let [static_near, static_far] = light.attenuation.unwrap_or([0.0; 2]);
        let colour = self.colour.sample(t, lerp_colour).unwrap_or(light.colour);
        let intensity = self
            .intensity
            .sample(t, lerp_f32)
            .unwrap_or(light.intensity);
        let near = self.near.sample(t, lerp_f32).unwrap_or(static_near);
        let far = self.far.sample(t, lerp_f32).unwrap_or(static_far);
        state.colour = colour;
        state.intensity = intensity;
        // Exact compare against `0.0`.
        if far != 0.0 {
            state.attenuation = Some([near, far]);
        }
    }

    /// Reads one record, leaving `cur` just past its key data.
    ///
    /// # Errors
    ///
    /// [`MaterialError::Cursor`] on truncation,
    /// [`MaterialError::SectionSizeOverflow`] when the key data's size does
    /// not fit.
    pub fn read(cur: &mut Cursor<'_>) -> Result<Self, MaterialError> {
        let light_id = cur.u32_le()?; // +0x00
        let unread_04 = cur.u32_le()?; // +0x04
        let n_colour = cur.u32_le()?; // +0x08
        let n_intensity = cur.u32_le()?; // +0x0C
        let n_near = cur.u32_le()?; // +0x10
        let n_far = cur.u32_le()?; // +0x14
        // The key block's size, in 64-bit: every term is at most 2^35, so the
        // checked chain cannot wrap; it says so structurally.
        let floats = u64::from(n_intensity)
            .checked_add(u64::from(n_near))
            .and_then(|sum| sum.checked_add(u64::from(n_far)))
            .and_then(|sum| sum.checked_mul(FLOAT_KEY_LEN));
        let extra = u64::from(n_colour)
            .checked_mul(COLOUR_KEY_LEN)
            .zip(floats)
            .and_then(|(colour, floats)| colour.checked_add(floats))
            .ok_or(MaterialError::SectionSizeOverflow)?;
        let extra = usize::try_from(extra).map_err(|_| MaterialError::SectionSizeOverflow)?;
        // The whole key block must be present before any track allocates, so
        // every count below is bounded by bytes that exist.
        let mut keys = cur.window(cur.position(), extra)?;
        cur.skip(extra)?;
        let colour = read_track(&mut keys, n_colour, Cursor::array::<3>)?;
        let intensity = read_track(&mut keys, n_intensity, Cursor::f32_le)?;
        let near = read_track(&mut keys, n_near, Cursor::f32_le)?;
        let far = read_track(&mut keys, n_far, Cursor::f32_le)?;
        Ok(Self {
            light_id,
            unread_04,
            colour,
            intensity,
            near,
            far,
        })
    }
}

/// One key time converted: `f32` seconds to `i32` ticks, `seconds * 100000.0`
/// truncated and saturated (a NaN is `0`), which Rust's `as` is.
#[must_use]
pub fn seconds_to_ticks(seconds: f32) -> i32 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the client's saturating convert"
    )]
    let ticks = (seconds * 100_000.0) as i32;
    ticks
}

/// `count` times, then `count` values, from `keys`.
fn read_track<'a, T>(
    keys: &mut Cursor<'a>,
    count: u32,
    mut value: impl FnMut(&mut Cursor<'a>) -> Result<T, eden_core::CursorError>,
) -> Result<Track<T>, MaterialError> {
    let count = usize::try_from(count).map_err(|_| MaterialError::SectionSizeOverflow)?;
    // Bounded by the window the caller sized from these same counts.
    let count = keys.bounded_count(count, 4)?;
    let mut times = Vec::with_capacity(count);
    for _ in 0..count {
        times.push(seconds_to_ticks(keys.f32_le()?));
    }
    let mut values = Vec::with_capacity(count);
    for _ in 0..count {
        values.push(value(keys)?);
    }
    Ok(Track { times, values })
}

/// Reads the whole table, leaving `cur` just past it.
///
/// `count` is [`super::GeometryHeader::table_18_count`].
///
/// # Errors
///
/// As [`LightAnim::read`].
pub fn parse(cur: &mut Cursor<'_>, count: u16) -> Result<Vec<LightAnim>, MaterialError> {
    let count = cur.bounded_count(usize::from(count), LIGHT_ANIM_HEADER_LEN)?;
    let mut anims = Vec::with_capacity(count);
    for _ in 0..count {
        anims.push(LightAnim::read(cur)?);
    }
    Ok(anims)
}

/// The animation over one model: every record in table order at time `t`, into
/// `states` (one per light, from [`LightState::at_rest`]). A record whose id is
/// outside the table is skipped.
pub fn animate_lights(
    anims: &[LightAnim],
    lights: &[ModelLight],
    t: i32,
    states: &mut [LightState],
) {
    for anim in anims {
        let Some(index) = anim.light_index(lights.len()) else {
            continue;
        };
        if let (Some(light), Some(state)) = (lights.get(index), states.get_mut(index)) {
            anim.apply(light, t, state);
        }
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, reason = "test fixtures at fixed offsets")]
mod tests {
    use super::{LightAnim, LightState, Track, animate_lights, lerp_colour, parse};
    use crate::material::{LightKind, ModelLight};
    use eden_core::Cursor;

    fn light(far: f32) -> ModelLight {
        ModelLight {
            kind: LightKind::Omni,
            colour: [10, 20, 30],
            intensity: 2.0,
            attenuation: (far != 0.0).then_some([1.0, far]),
            vector: [0.0; 3],
        }
    }

    /// A record: id 1, colour keys at 0 and 1 s, intensity keys at 0, 0.5
    /// and 1 s, no near, far keys at 0 and 1 s (file times are `f32`
    /// seconds).
    fn record() -> Vec<u8> {
        let mut b = Vec::new();
        for word in [1u32, 0xDEAD, 2, 3, 0, 2] {
            b.extend_from_slice(&word.to_le_bytes());
        }
        for t in [0.0f32, 1.0] {
            b.extend_from_slice(&t.to_le_bytes());
        }
        b.extend_from_slice(&[0, 0, 0, 200, 100, 50]);
        for t in [0.0f32, 0.5, 1.0] {
            b.extend_from_slice(&t.to_le_bytes());
        }
        for v in [1.0f32, 3.0, 2.0] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        for t in [0.0f32, 1.0] {
            b.extend_from_slice(&t.to_le_bytes());
        }
        for v in [100.0f32, 300.0] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b
    }

    /// The table decodes to the counts and keys it declares, in the order
    /// colour, intensity, near, far, consuming exactly its span; the
    /// sampler clamps at both ends, interpolates between keys (binary search
    /// over three keys) and keeps a track with no keys at the static value.
    ///
    /// Fails on a track order swapped, a colour key read as 8 bytes, times read
    /// as integers (they convert from seconds to ticks), a lerp from the wrong
    /// end, or a clamp that loops.
    #[test]
    fn a_light_animation_decodes_and_samples_as_animate_lights_does() {
        let mut bytes = record();
        bytes.extend_from_slice(&[0xAA; 3]);
        let mut cur = Cursor::new(&bytes);
        let anims = parse(&mut cur, 1).expect("parses");
        assert_eq!(cur.position(), bytes.len() - 3, "exact span");
        let anim = &anims[0];
        assert_eq!((anim.light_id, anim.unread_04), (1, 0xDEAD));
        assert_eq!(anim.colour.values, [[0, 0, 0], [200, 100, 50]]);
        assert_eq!(
            anim.intensity.times,
            [0, 50_000, 100_000],
            "seconds to ticks"
        );
        assert_eq!(anim.near.times, []);

        let rec = light(500.0);
        let at = |t| {
            let mut state = [LightState::at_rest(&rec)];
            animate_lights(&anims, std::slice::from_ref(&rec), t, &mut state);
            state[0]
        };
        let before = at(-10_000);
        assert_eq!(before.colour, [0, 0, 0]);
        assert!((before.intensity - 1.0).abs() < 1e-6);
        assert_eq!(before.attenuation, Some([1.0, 100.0]), "near keeps static");
        let mid = at(25_000);
        assert_eq!(mid.colour, [50, 25, 12], "truncated per byte");
        assert!((mid.intensity - 2.0).abs() < 1e-6);
        let late = at(75_000);
        assert!((late.intensity - 2.5).abs() < 1e-6, "second segment");
        let after = at(1_000_000);
        assert_eq!(after.colour, [200, 100, 50]);
        assert!((after.intensity - 2.0).abs() < 1e-6, "holds the last key");
        assert_eq!(after.attenuation, Some([1.0, 300.0]));
    }

    /// A far that samples to `0.0` leaves the attenuation, so the light keeps
    /// what it had; ids outside the table are skipped; a one-key track holds its
    /// key.
    #[test]
    fn a_zero_far_keeps_the_last_attenuation_and_bad_ids_do_nothing() {
        let rec = light(500.0);
        let far_zero = LightAnim {
            light_id: 1,
            far: Track {
                times: vec![0],
                values: vec![0.0],
            },
            intensity: Track {
                times: vec![0],
                values: vec![7.0],
            },
            ..LightAnim::default()
        };
        let mut state = [LightState::at_rest(&rec)];
        animate_lights(
            std::slice::from_ref(&far_zero),
            std::slice::from_ref(&rec),
            5,
            &mut state,
        );
        assert_eq!(state[0].attenuation, Some([1.0, 500.0]));
        assert!((state[0].intensity - 7.0).abs() < 1e-6);

        for light_id in [0, 2] {
            let bad = LightAnim {
                light_id,
                ..far_zero.clone()
            };
            let mut state = [LightState::at_rest(&rec)];
            animate_lights(&[bad], std::slice::from_ref(&rec), 5, &mut state);
            assert_eq!(state[0], LightState::at_rest(&rec), "id {light_id}");
        }
    }

    /// Truncated key data and an impossible count fail before allocating.
    #[test]
    fn a_truncated_or_oversized_table_fails() {
        let bytes = record();
        let short = &bytes[..bytes.len() - 1];
        assert!(parse(&mut Cursor::new(short), 1).is_err());
        assert!(parse(&mut Cursor::new(&bytes), 0xFFFF).is_err());
        let mut huge = vec![0u8; 0x18];
        huge[0x08..0x0C].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse(&mut Cursor::new(&huge), 1).is_err());
    }

    #[test]
    fn colour_lerp_truncates_toward_zero() {
        assert_eq!(lerp_colour([255, 0, 10], [0, 255, 11], 0.5), [127, 127, 10]);
    }
}
