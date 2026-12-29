//! The two variable-length codecs — the only compression in the animation
//! format.
//!
//! Both share a byte shape and differ in everything else, which is the trap:
//! **their sign bits mean opposite things**, they cap at different lengths,
//! and one is second-order while the other is first-order. Reading either
//! with the other's rules produces numbers, not errors.
//!
//! | | [`expand_times`] | [`expand_angle`] |
//! |---|---|---|
//! | Predictor | `2*last1 - last2` (second order) | `previous` (first order) |
//! | Payload bits | `6 + 7 + 7 + 7 + 5 = 32` | `6 + 7 + 3 = 16` |
//! | Bit `0x40` of byte 0 | set = **add** | set = **subtract** |
//! | Output | `u32` tick | `u16` angle word |
//!
//! Byte layout is common: byte 0 is `[continue:1][sign:1][payload:6]`, every
//! continuation byte is `[continue:1][payload:7]`, and the final byte of the
//! longest form carries a **narrowed** payload that is range-checked.
//! A second-order predictor is why this compresses at all: a uniformly spaced
//! key track encodes to one byte per key, because the second difference of a
//! straight line is zero.

use eden_core::Cursor;

use super::{AnimationError, saturating_u32};

/// Longest legal encoding of one key-time value, in bytes.
///
/// The fifth byte is range-checked against `0x1F`, because `6 + 7 + 7 + 7 + 5`
/// exhausts a `u32`.
pub const TIME_VALUE_MAX_BYTES: usize = 5;

/// Longest legal encoding of one angle delta, in bytes.
///
/// The third byte is range-checked against `8`, because `6 + 7 + 3` exhausts a
/// `u16`.
pub const ANGLE_VALUE_MAX_BYTES: usize = 3;

/// Shortest legal encoding of one value in either codec, in bytes.
///
/// The allocation bound for every VLE-coded run: a track of `n` keys cannot
/// be encoded in fewer than `n` bytes, whichever codec it uses.
pub const VALUE_MIN_BYTES: usize = 1;

/// Decodes one bone channel's key times: `count` delta-delta VLE values.
///
/// Reconstruction is `value = (2 * last1 - last2) ± magnitude`, in wrapping
/// `u32` arithmetic, seeded with `last1 = last2 = 0`.
///
/// **Non-decreasing output is enforced, not assumed.** A reconstructed value
/// below its predecessor is a failure: the format's cheapest detector of a
/// stream read one byte out of phase, and one of the parser's two
/// machine-checkable invariants.
///
/// # Errors
///
/// * [`AnimationError::Cursor`] — the stream ended mid-value, or `count`
///   values could not fit in the bytes remaining even at one byte each.
/// * [`AnimationError::TimeValueOverlong`] — a fifth byte above `0x1F`.
/// * [`AnimationError::TimesNotMonotonic`] — a value below its predecessor.
pub fn expand_times(cur: &mut Cursor<'_>, count: usize) -> Result<Vec<u32>, AnimationError> {
    // A wire-supplied count never sizes an allocation unchecked: refuse it
    // against the shortest encoding one value can possibly have.
    let capacity = cur.bounded_count(count, VALUE_MIN_BYTES)?;
    if let Some((out, used)) =
        remaining(cur).and_then(|rest| times_from_slice(rest, count, capacity))
    {
        cur.skip(used)?;
        return Ok(out);
    }
    // A value the slice walk would not decode: this walk reports it.
    let mut out = Vec::with_capacity(capacity);

    let mut last1: u32 = 0;
    let mut last2: u32 = 0;
    for index in 0..count {
        let (magnitude, add) = read_time_value(cur)?;
        // The predictor, in wrapping arithmetic.
        let predicted = last1.wrapping_mul(2).wrapping_sub(last2);
        let value = if add {
            predicted.wrapping_add(magnitude)
        } else {
            predicted.wrapping_sub(magnitude)
        };
        if value < last1 {
            return Err(AnimationError::TimesNotMonotonic {
                index: saturating_u32(index),
                previous: last1,
                found: value,
            });
        }
        out.push(value);
        last2 = last1;
        last1 = value;
    }
    Ok(out)
}

/// Decodes one signed-delta VLE angle word, applied to `previous`.
///
/// Each rotation key holds three of these, one per Euler axis, and each is
/// seeded with the *same axis*'s value from the previous key, the first key
/// seeding from `0`. The result wraps in `u16`, which is what makes the
/// encoding sound across the `[-π, +π]` seam.
///
/// Note the sign convention, which is the **opposite** of [`expand_times`]:
/// bit `0x40` of the first byte set means *subtract*.
///
/// # Errors
///
/// * [`AnimationError::Cursor`] — the stream ended mid-value.
/// * [`AnimationError::AngleValueOverlong`] — a third byte of `8` or more.
pub fn expand_angle(cur: &mut Cursor<'_>, previous: u16) -> Result<u16, AnimationError> {
    let first = cur.u8()?;
    let mut magnitude = u16::from(first & 0x3F);
    let subtract = first & 0x40 != 0;

    if first & 0x80 != 0 {
        let second = cur.u8()?;
        magnitude |= u16::from(second & 0x7F) << 6;
        if second & 0x80 != 0 {
            let third = cur.u8()?;
            // 6 + 7 + 3 = 16 payload bits; anything that would not fit is
            // refused rather than truncated.
            if third >= 8 {
                return Err(AnimationError::AngleValueOverlong { found: third });
            }
            magnitude |= u16::from(third) << 13;
        }
    }

    Ok(if subtract {
        previous.wrapping_sub(magnitude)
    } else {
        previous.wrapping_add(magnitude)
    })
}

/// The bytes `cur` has not read yet.
pub(crate) fn remaining<'a>(cur: &Cursor<'a>) -> Option<&'a [u8]> {
    cur.clone().take(cur.remaining()).ok()
}

/// [`expand_times`]' loop over `bytes` (the cursor's unread bytes) by index
/// rather than through the cursor: the times and how many bytes they took,
/// or `None` at the first value that is truncated, overlong or below its
/// predecessor — the caller then walks again through the cursor, which
/// reports it. The same arithmetic, so the same values. This walk exists for
/// speed: per-byte cursor reads are a large part of a skeleton decode.
fn times_from_slice(bytes: &[u8], count: usize, capacity: usize) -> Option<(Vec<u32>, usize)> {
    let mut out = Vec::with_capacity(capacity);
    let (mut last1, mut last2, mut at) = (0u32, 0u32, 0usize);
    for _ in 0..count {
        let (magnitude, add, len) = time_value_in(bytes.get(at..)?)?;
        at = at.checked_add(len)?;
        let predicted = last1.wrapping_mul(2).wrapping_sub(last2);
        let value = if add {
            predicted.wrapping_add(magnitude)
        } else {
            predicted.wrapping_sub(magnitude)
        };
        if value < last1 {
            return None;
        }
        out.push(value);
        last2 = last1;
        last1 = value;
    }
    Some((out, at))
}

/// [`read_time_value`] at the start of `bytes`: the magnitude, the add bit
/// and the value's length, or `None` where that one fails.
fn time_value_in(bytes: &[u8]) -> Option<(u32, bool, usize)> {
    let &first = bytes.first()?;
    let mut magnitude = u32::from(first & 0x3F);
    let add = first & 0x40 != 0;
    if first & 0x80 == 0 {
        return Some((magnitude, add, 1));
    }
    let &second = bytes.get(1)?;
    magnitude |= u32::from(second & 0x7F) << 6;
    if second & 0x80 == 0 {
        return Some((magnitude, add, 2));
    }
    let &third = bytes.get(2)?;
    magnitude |= u32::from(third & 0x7F) << 13;
    if third & 0x80 == 0 {
        return Some((magnitude, add, 3));
    }
    let &fourth = bytes.get(3)?;
    magnitude |= u32::from(fourth & 0x7F) << 20;
    if fourth & 0x80 == 0 {
        return Some((magnitude, add, 4));
    }
    let &fifth = bytes.get(4)?;
    if fifth > 0x1F {
        return None;
    }
    magnitude |= u32::from(fifth) << 27;
    Some((magnitude, add, TIME_VALUE_MAX_BYTES))
}

/// `count` rotation keys' angle words off `bytes` (the cursor's unread
/// bytes), as `count * 3` [`expand_angle`] calls read them — each axis seeded
/// with its own previous word, the first key from `0` — and how many bytes
/// they took; `None` at the first word that is truncated or overlong, where
/// the caller walks again through the cursor. As [`times_from_slice`], for
/// speed.
pub(crate) fn angle_words(
    bytes: &[u8],
    count: usize,
    capacity: usize,
) -> Option<(Vec<[u16; 3]>, usize)> {
    let mut out = Vec::with_capacity(capacity);
    let (mut words, mut at) = ([0u16; 3], 0usize);
    for _ in 0..count {
        for word in &mut words {
            let (value, len) = angle_value_in(bytes.get(at..)?, *word)?;
            *word = value;
            at = at.checked_add(len)?;
        }
        out.push(words);
    }
    Some((out, at))
}

/// [`expand_angle`] at the start of `bytes`: the word and the value's
/// length, or `None` where that one fails.
fn angle_value_in(bytes: &[u8], previous: u16) -> Option<(u16, usize)> {
    let &first = bytes.first()?;
    let mut magnitude = u16::from(first & 0x3F);
    let subtract = first & 0x40 != 0;
    let mut len = 1;
    if first & 0x80 != 0 {
        let &second = bytes.get(1)?;
        magnitude |= u16::from(second & 0x7F) << 6;
        len = 2;
        if second & 0x80 != 0 {
            let &third = bytes.get(2)?;
            if third >= 8 {
                return None;
            }
            magnitude |= u16::from(third) << 13;
            len = ANGLE_VALUE_MAX_BYTES;
        }
    }
    let word = if subtract {
        previous.wrapping_sub(magnitude)
    } else {
        previous.wrapping_add(magnitude)
    };
    Some((word, len))
}

/// Reads one key-time VLE value, returning its magnitude and whether it is to
/// be added (bit `0x40` set) rather than subtracted.
fn read_time_value(cur: &mut Cursor<'_>) -> Result<(u32, bool), AnimationError> {
    let first = cur.u8()?;
    let mut magnitude = u32::from(first & 0x3F);
    let add = first & 0x40 != 0;

    if first & 0x80 != 0 {
        let second = cur.u8()?;
        magnitude |= u32::from(second & 0x7F) << 6;
        if second & 0x80 != 0 {
            let third = cur.u8()?;
            magnitude |= u32::from(third & 0x7F) << 13;
            if third & 0x80 != 0 {
                let fourth = cur.u8()?;
                magnitude |= u32::from(fourth & 0x7F) << 20;
                if fourth & 0x80 != 0 {
                    let fifth = cur.u8()?;
                    // 6 + 7 + 7 + 7 + 5 = 32 payload bits. A larger value fails;
                    // it is not masked.
                    if fifth > 0x1F {
                        return Err(AnimationError::TimeValueOverlong { found: fifth });
                    }
                    magnitude |= u32::from(fifth) << 27;
                }
            }
        }
    }

    Ok((magnitude, add))
}

#[cfg(test)]
mod tests {
    use super::{ANGLE_VALUE_MAX_BYTES, TIME_VALUE_MAX_BYTES, expand_angle, expand_times};
    use crate::animation::AnimationError;
    use eden_core::Cursor;

    /// Encodes one key-time magnitude, so the round trip exercises the decoder
    /// against an independent construction rather than against itself.
    fn encode_time(magnitude: u32, add: bool) -> Vec<u8> {
        let mut out = Vec::new();
        let sign = if add { 0x40 } else { 0x00 };
        let mut rest = magnitude >> 6;
        let mut byte = u8::try_from(magnitude & 0x3F).expect("six bits") | sign;
        if rest != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        for _ in 0..3 {
            if rest == 0 {
                break;
            }
            let mut continuation = u8::try_from(rest & 0x7F).expect("seven bits");
            rest >>= 7;
            if rest != 0 {
                continuation |= 0x80;
            }
            out.push(continuation);
        }
        if rest != 0 {
            out.push(u8::try_from(rest).expect("five bits remain"));
        }
        out
    }

    fn encode_angle(magnitude: u16, subtract: bool) -> Vec<u8> {
        let mut out = Vec::new();
        let sign = if subtract { 0x40 } else { 0x00 };
        let mut rest = magnitude >> 6;
        let mut byte = u8::try_from(magnitude & 0x3F).expect("six bits") | sign;
        if rest != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if rest != 0 {
            let mut b = u8::try_from(rest & 0x7F).expect("seven bits");
            rest >>= 7;
            if rest != 0 {
                b |= 0x80;
            }
            out.push(b);
            if rest != 0 {
                out.push(u8::try_from(rest).expect("three bits remain"));
            }
        }
        out
    }

    #[test]
    fn the_predictor_is_second_order_and_a_set_sign_bit_adds() {
        // Each row: the encoded `(magnitude, sign)` keys and the times.
        type Case<'a> = (&'a [(u32, bool)], &'a [u32]);
        let cases: [Case<'_>; 3] = [
            // The whole point of the predictor: the first two deltas prime it,
            // then every second difference is zero and each key costs its
            // first byte and no more.
            (
                &[(0, true), (60, true), (0, true), (0, true)],
                &[0, 60, 120, 180],
            ),
            // Second differences of +10 then +20.
            (&[(0, true), (10, true), (20, true)], &[0, 10, 40]),
            // A cleared sign bit: predicted 200 less 50. Still non-decreasing.
            (&[(0, true), (100, true), (50, false)], &[0, 100, 150]),
        ];
        for (keys, expected) in cases {
            let bytes: Vec<u8> = keys
                .iter()
                .flat_map(|&(magnitude, adds)| encode_time(magnitude, adds))
                .collect();
            if expected.len() == 4 {
                assert_eq!(bytes.len(), 4, "one byte per key");
            }
            let mut cur = Cursor::new(&bytes);
            let times = expand_times(&mut cur, keys.len()).expect("a well-formed track");
            assert_eq!(times, expected);
            assert!(cur.is_empty(), "{expected:?}");
        }
    }

    #[test]
    fn every_encodable_time_magnitude_round_trips() {
        for magnitude in [
            0,
            1,
            0x3F,
            0x40,
            0x1FFF,
            0x2000,
            0x000F_FFFF,
            0x0010_0000,
            0x07FF_FFFF,
            0x0800_0000,
            u32::MAX,
        ] {
            let bytes = encode_time(magnitude, true);
            assert!(bytes.len() <= TIME_VALUE_MAX_BYTES, "{magnitude:#x}");
            let mut cur = Cursor::new(&bytes);
            let out = expand_times(&mut cur, 1).expect("one value");
            assert_eq!(out, vec![magnitude], "{magnitude:#x}");
        }
    }

    #[test]
    fn a_decreasing_time_is_refused() {
        // 0, 100, then predicted 200 less 150 = 50, below its predecessor.
        let mut bytes = encode_time(0, true);
        bytes.extend(encode_time(100, true));
        bytes.extend(encode_time(150, false));
        let mut cur = Cursor::new(&bytes);
        assert!(matches!(
            expand_times(&mut cur, 3),
            Err(AnimationError::TimesNotMonotonic {
                index: 2,
                previous: 100,
                found: 50
            })
        ));
    }

    #[test]
    fn an_overlong_fifth_byte_is_refused() {
        let bytes = [0xC0, 0x80, 0x80, 0x80, 0x20];
        let mut cur = Cursor::new(&bytes);
        assert!(matches!(
            expand_times(&mut cur, 1),
            Err(AnimationError::TimeValueOverlong { found: 0x20 })
        ));
        // 0x1F is the largest accepted.
        let bytes = [0xC0, 0x80, 0x80, 0x80, 0x1F];
        let mut cur = Cursor::new(&bytes);
        assert_eq!(
            expand_times(&mut cur, 1).expect("the boundary value"),
            vec![0x1F << 27]
        );
    }

    #[test]
    fn a_value_truncated_at_any_continuation_byte_is_refused() {
        // Every prefix of a five-byte value, each ending on a byte that
        // promises another.
        for len in 1..TIME_VALUE_MAX_BYTES {
            let bytes = vec![0x80u8; len];
            let mut cur = Cursor::new(&bytes);
            assert!(
                expand_times(&mut cur, 1).is_err(),
                "{len} bytes all promising a continuation must not decode"
            );
        }
    }

    #[test]
    fn a_hostile_count_reserves_nothing() {
        // Two bytes cannot hold 4 billion keys, and the refusal has to happen
        // before the reserve, not during the walk.
        let bytes = [0x00u8, 0x00];
        let mut cur = Cursor::new(&bytes);
        assert!(matches!(
            expand_times(&mut cur, usize::try_from(u32::MAX).expect("64-bit usize")),
            Err(AnimationError::Cursor(_))
        ));
    }

    #[test]
    fn zero_keys_consume_nothing() {
        let bytes = [0xFFu8; 4];
        let mut cur = Cursor::new(&bytes);
        assert_eq!(expand_times(&mut cur, 0).expect("an empty track"), vec![]);
        assert_eq!(cur.position(), 0);
    }

    #[test]
    fn the_angle_sign_bit_is_the_other_way_round() {
        // Same bit, opposite meaning to expand_times. This is the trap the
        // module docs name.
        let plus = encode_angle(5, false);
        let minus = encode_angle(5, true);
        assert_eq!(plus[0] & 0x40, 0x00);
        assert_eq!(minus[0] & 0x40, 0x40);

        let mut cur = Cursor::new(&plus);
        assert_eq!(expand_angle(&mut cur, 100).expect("a value"), 105);
        let mut cur = Cursor::new(&minus);
        assert_eq!(expand_angle(&mut cur, 100).expect("a value"), 95);
    }

    #[test]
    fn an_angle_delta_wraps_in_u16() {
        // The seam at +/-pi is crossed by wrapping, not by clamping.
        let bytes = encode_angle(10, true);
        let mut cur = Cursor::new(&bytes);
        assert_eq!(expand_angle(&mut cur, 5).expect("a value"), 65531);

        let bytes = encode_angle(10, false);
        let mut cur = Cursor::new(&bytes);
        assert_eq!(expand_angle(&mut cur, 65531).expect("a value"), 5);
    }

    #[test]
    fn every_encodable_angle_magnitude_round_trips() {
        for magnitude in [0u16, 1, 0x3F, 0x40, 0x1FFF, 0x2000, 0xFFFF] {
            let bytes = encode_angle(magnitude, false);
            assert!(bytes.len() <= ANGLE_VALUE_MAX_BYTES, "{magnitude:#x}");
            let mut cur = Cursor::new(&bytes);
            assert_eq!(
                expand_angle(&mut cur, 0).expect("one value"),
                magnitude,
                "{magnitude:#x}"
            );
        }
    }

    #[test]
    fn an_overlong_third_angle_byte_is_refused() {
        let bytes = [0x80u8, 0x80, 0x08];
        let mut cur = Cursor::new(&bytes);
        assert!(matches!(
            expand_angle(&mut cur, 0),
            Err(AnimationError::AngleValueOverlong { found: 8 })
        ));
        // 7 is the largest accepted.
        let bytes = [0x80u8, 0x80, 0x07];
        let mut cur = Cursor::new(&bytes);
        assert_eq!(
            expand_angle(&mut cur, 0).expect("the boundary value"),
            0xE000
        );
    }

    #[test]
    fn a_truncated_angle_is_refused() {
        for bytes in [vec![0x80u8], vec![0x80, 0x80]] {
            let mut cur = Cursor::new(&bytes);
            assert!(expand_angle(&mut cur, 0).is_err());
        }
    }

    mod properties {
        use super::super::{expand_angle, expand_times};
        use eden_core::Cursor;

        quickcheck::quickcheck! {
            /// No byte sequence and no count make either codec panic, and
            /// neither ever yields more values than the input has bytes.
            fn qc_codecs_never_panic(bytes: Vec<u8>, count: u16) -> bool {
                let len = bytes.len();
                let mut cur = Cursor::new(&bytes);
                let times_ok = match expand_times(&mut cur, usize::from(count)) {
                    Ok(v) => v.len() <= len && v.len() == usize::from(count),
                    Err(_) => true,
                };
                let mut cur = Cursor::new(&bytes);
                let _ = expand_angle(&mut cur, count);
                times_ok
            }

            /// Whatever it decodes, a successful `expand_times` is
            /// non-decreasing.
            fn qc_times_are_non_decreasing(bytes: Vec<u8>, count: u8) -> bool {
                let mut cur = Cursor::new(&bytes);
                match expand_times(&mut cur, usize::from(count)) {
                    Ok(v) => v.windows(2).all(|w| w[0] <= w[1]),
                    Err(_) => true,
                }
            }

            /// A successful decode never reads past the buffer, and always
            /// leaves the cursor where it stopped.
            fn qc_decode_stays_in_bounds(bytes: Vec<u8>, count: u8) -> bool {
                let len = bytes.len();
                let mut cur = Cursor::new(&bytes);
                let _ = expand_times(&mut cur, usize::from(count));
                cur.position() <= len
            }
        }
    }
}
