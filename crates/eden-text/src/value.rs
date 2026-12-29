//! The base-`0x7F00` value codec: string ids, security fields and numeric
//! parameters are all chains of *value words*.
//!
//! ```text
//! value_word := 0x0100 + digit             ; last word of the chain
//!             | 0x8000 | (0x0100 + digit)  ; continuation ("MORE") word
//! digit      in [0, 0x7EFF]                ; radix 0x7F00, most significant first
//! ```
//!
//! GWCA is wrong about the encoder (see [`encode_u32`]) and GWToolbox is wrong about the decoder
//! (`GetNumericSegment` reads one word and ignores the MORE bit, so any value `>= 0x7F00` comes out
//! silently wrong).
//!
//! **The arithmetic is deliberately wrapping.** Retail wraps at 32 bits and
//! accepts chains of any length, so `wrapping_*` is the behaviour-compatible
//! choice, not an oversight. Chain *length* is bounded by the input slice, which
//! the cursor enforces for free.

use crate::cursor::UnitCursor;
use crate::error::{EncStrError, Production};
use crate::{WORD_BIT_MORE, WORD_VALUE_BASE};

/// The radix. `0x7F00` distinct digits per word.
pub const VALUE_RADIX: u32 = 0x7F00;

/// Largest digit a single value word can carry (`VALUE_RADIX - 1`).
pub const MAX_DIGIT: u16 = 0x7EFF;

/// Reads one value chain as a `u32`.
///
/// The retail client aborts on both error paths; Eden returns them.
///
/// # Errors
///
/// - [`EncStrError::UnexpectedEnd`] — the chain ran past the end of the input
/// - [`EncStrError::ExpectedValueWord`] — a unit's masked value was below
///   `WORD_VALUE_BASE`.
pub(crate) fn read_u32(cur: &mut UnitCursor<'_>) -> Result<u32, EncStrError> {
    let mut value: u32 = 0;
    loop {
        let at = cur.index();
        let word = cur.read(Production::ValueChain)?;
        let masked = u32::from(word & !WORD_BIT_MORE);
        if masked < u32::from(WORD_VALUE_BASE) {
            return Err(EncStrError::ExpectedValueWord { at, unit: word });
        }
        if word & WORD_BIT_MORE == 0 {
            // Final word: `value += w - WORD_VALUE_BASE`.
            return Ok(value.wrapping_add(masked.wrapping_sub(u32::from(WORD_VALUE_BASE))));
        }
        // Continuation. `(value + digit) * RADIX` with `digit == masked -
        // WORD_VALUE_BASE`, written that way so the subtraction cannot
        // underflow before the multiply.
        value = value
            .wrapping_add(masked.wrapping_sub(u32::from(WORD_VALUE_BASE)))
            .wrapping_mul(VALUE_RADIX);
    }
}

/// Reads one value chain as a `u64` — the security field's parser.
///
/// Same shape as [`read_u32`] at 64-bit width: `(value + digit) * 0x7F00` is a
/// full 64-bit multiply.
///
/// # Errors
///
/// As [`read_u32`].
pub(crate) fn read_u64(cur: &mut UnitCursor<'_>) -> Result<u64, EncStrError> {
    let mut value: u64 = 0;
    loop {
        let at = cur.index();
        let word = cur.read(Production::ValueChain)?;
        let masked = u64::from(word & !WORD_BIT_MORE);
        if masked < u64::from(WORD_VALUE_BASE) {
            return Err(EncStrError::ExpectedValueWord { at, unit: word });
        }
        if word & WORD_BIT_MORE == 0 {
            return Ok(value.wrapping_add(masked.wrapping_sub(u64::from(WORD_VALUE_BASE))));
        }
        value = value
            .wrapping_add(masked.wrapping_sub(u64::from(WORD_VALUE_BASE)))
            .wrapping_mul(u64::from(VALUE_RADIX));
    }
}

/// Encodes `value` as a value chain, most significant digit first.
///
/// The word count is
/// `ceil(log_0x7F00(value + 1))` — **at most 3 for any `u32`**.
///
/// GWCA's `UInt32ToEncStr` instead computes `value / 0x7F00 + 1`
/// (GWCA `UIMgr.cpp:1688`). That output is still decodable — the extra words are
/// leading zero digits — but it is *linear* in the value, so `0xFFFFFFFF`
/// would need 132,105 words, and because `EncString::reset` hands it an
/// 8-word buffer, every id at or above `7 * 0x7F00 == 0x37B00` silently fails
/// to encode. Eden uses the logarithmic form.
#[must_use]
#[expect(
    clippy::integer_division,
    clippy::arithmetic_side_effects,
    reason = "`scale` starts at 1 and is only ever multiplied or divided by \
              VALUE_RADIX, so it is never zero; the divisions are the \
              reference's own digit extraction and are exact by construction"
)]
pub fn encode_u32(value: u32) -> Vec<u16> {
    let mut out = Vec::with_capacity(3);
    let mut scale: u32 = 1;
    if value > u32::from(MAX_DIGIT) {
        while value / scale > u32::from(MAX_DIGIT) {
            scale = scale.wrapping_mul(VALUE_RADIX);
        }
        while scale != 1 {
            let digit = digit_u16((value / scale) % VALUE_RADIX);
            out.push(WORD_BIT_MORE | (WORD_VALUE_BASE.wrapping_add(digit)));
            scale /= VALUE_RADIX;
        }
    }
    out.push(WORD_VALUE_BASE.wrapping_add(digit_u16(value % VALUE_RADIX)));
    out
}

/// [`encode_u32`] at 64-bit width: the chain `read_u64` reads back (a
/// security field's). Assumed: retail writes a security field the same way.
#[must_use]
#[expect(
    clippy::integer_division,
    clippy::arithmetic_side_effects,
    reason = "as encode_u32: `scale` is a power of VALUE_RADIX, never zero"
)]
pub fn encode_u64(value: u64) -> Vec<u16> {
    let radix = u64::from(VALUE_RADIX);
    let max = u64::from(MAX_DIGIT);
    let mut out = Vec::with_capacity(5);
    let mut scale: u64 = 1;
    if value > max {
        while value / scale > max {
            scale = scale.wrapping_mul(radix);
        }
        while scale != 1 {
            let digit = digit_u16_64((value / scale) % radix);
            out.push(WORD_BIT_MORE | (WORD_VALUE_BASE.wrapping_add(digit)));
            scale /= radix;
        }
    }
    out.push(WORD_VALUE_BASE.wrapping_add(digit_u16_64(value % radix)));
    out
}

/// [`digit_u16`] for a 64-bit remainder.
fn digit_u16_64(digit: u64) -> u16 {
    u16::try_from(digit).unwrap_or(MAX_DIGIT)
}

/// Narrows a value already reduced modulo [`VALUE_RADIX`], so it always fits.
///
/// `% VALUE_RADIX` leaves a value `<= MAX_DIGIT` (`0x7EFF`), well inside
/// `u16`; the fallback keeps the narrowing total without an `unwrap`.
fn digit_u16(digit: u32) -> u16 {
    u16::try_from(digit).unwrap_or(MAX_DIGIT)
}

#[cfg(test)]
mod tests {
    use super::{encode_u32, read_u32, read_u64};
    use crate::cursor::UnitCursor;
    use crate::error::{EncStrError, Production};
    use crate::test_support::le_bytes;

    fn decode32(units: &[u16]) -> Result<u32, EncStrError> {
        let bytes = le_bytes(units);
        read_u32(&mut UnitCursor::new(&bytes).expect("even"))
    }

    fn decode64(units: &[u16]) -> Result<u64, EncStrError> {
        let bytes = le_bytes(units);
        read_u64(&mut UnitCursor::new(&bytes).expect("even"))
    }

    // Expected: single-word chains are the identity `w - 0x100`.
    #[test]
    fn single_word_chain_is_the_word_minus_the_value_base() {
        assert_eq!(decode32(&[0x0100]).unwrap(), 0);
        assert_eq!(decode32(&[0x0101]).unwrap(), 1);
        assert_eq!(
            decode32(&[0x0108]).unwrap(),
            8,
            "the id-8 template in \u{a7}4"
        );
        assert_eq!(decode32(&[0x7FFF]).unwrap(), 0x7EFF, "the largest digit");
    }

    // Expected: an annotated real string
    // `0x8101 0x7B91 ...`: id + password + %num1%.
    // 63889 is that id, computed independently of this implementation.
    #[test]
    fn multi_word_chain_accumulates_base_0x7f00_big_endian() {
        assert_eq!(decode32(&[0x8101, 0x0100]).unwrap(), 0x7F00);
        assert_eq!(decode32(&[0x8101, 0x7B91]).unwrap(), 63889);
    }

    // Expected: the 64-bit chain, the annotated string's password words included.
    #[test]
    fn u64_chain_uses_the_same_algorithm_at_64_bits() {
        assert_eq!(decode64(&[0x0108]).unwrap(), 8);
        assert_eq!(
            decode64(&[0xC686, 0xE490, 0x6922]).unwrap(),
            18_813_851_195_426,
            "the security field from the worked example"
        );
    }

    // The 64-bit encoder reads back through the 64-bit reader, the
    // annotated string's password included.
    #[test]
    fn u64_encode_round_trips_through_the_64_bit_reader() {
        assert_eq!(
            super::encode_u64(18_813_851_195_426),
            [0xC686, 0xE490, 0x6922]
        );
        for v in [0, 1, 0x7EFF, 0x7F00, u64::from(u32::MAX), u64::MAX] {
            assert_eq!(decode64(&super::encode_u64(v)).unwrap(), v, "{v:#x}");
        }
    }

    // Expected: a value word needs `(w & 0x7FFF) >= 0x100`.
    #[test]
    fn a_unit_below_the_value_base_is_not_a_value_word() {
        assert_eq!(
            decode32(&[0x00FF]).unwrap_err(),
            EncStrError::ExpectedValueWord {
                at: 0,
                unit: 0x00FF
            }
        );
        // The MORE bit does not rescue it: 0x8000 | 0x00FF still masks to 0xFF.
        assert_eq!(
            decode32(&[0x80FF]).unwrap_err(),
            EncStrError::ExpectedValueWord {
                at: 0,
                unit: 0x80FF
            }
        );
    }

    // Expected: every unit is inside the buffer. GWCA reads one unit past the
    // buffer here; the cursor makes that impossible.
    #[test]
    fn a_chain_that_runs_off_the_end_is_truncation_not_an_overread() {
        assert_eq!(
            decode32(&[0x8101]).unwrap_err(),
            EncStrError::UnexpectedEnd {
                at: 1,
                while_parsing: Production::ValueChain
            }
        );
        assert_eq!(
            decode32(&[]).unwrap_err(),
            EncStrError::UnexpectedEnd {
                at: 0,
                while_parsing: Production::ValueChain
            }
        );
    }

    // Expected: the arithmetic is 32-bit and unchecked: `(value + digit) *
    // 0x7F00` wraps silently, and chains longer than three words are accepted
    // (fixture case `chain_five_words_overlong`). Expected values computed
    // independently of this implementation.
    #[test]
    fn overlong_chains_wrap_instead_of_overflowing() {
        let units = [0x8101, 0x8101, 0x8101, 0x8101, 0x8101, 0x8101, 0x0100];
        assert_eq!(decode32(&units).unwrap(), 3_187_769_088);
        assert_eq!(decode64(&units).unwrap(), 722_014_388_244_020_992);
    }

    // Expected: the annotated real string again -- encoding its id must
    // reproduce the exact words. The word count is logarithmic; GWCA's is
    // linear and overflows its buffer.
    #[test]
    fn encoding_reproduces_the_words_and_their_count_stays_logarithmic() {
        for (value, words) in [
            (0, &[0x0100][..]),
            (8, &[0x0108]),
            (0x7EFF, &[0x7FFF]),
            (0x7F00, &[0x8101, 0x0100]),
            (63889, &[0x8101, 0x7B91]),
            // GWCA silently fails at 7 * 0x7F00 and above.
            (0x0003_7B00, &[0x8107, 0x0300]),
            // GWCA would emit 132,105 words.
            (u32::MAX, &[0x8104, 0x8908, 0x08FF]),
        ] {
            assert_eq!(encode_u32(value), words, "value {value:#x}");
        }
    }
}
