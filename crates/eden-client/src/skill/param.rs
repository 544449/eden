//! The number a description shows, and how it is coloured and ranged.

use eden_text::CodedString;

use super::text::{LITERAL1, NUM1, NUM2, cat, encode, literal, num};

/// The rank the high column is the value at.
pub const PARAM_TOP_RANK: f32 = 15.0;

/// String id 8: wraps one literal (the encoding `(8, 7, text)`).
pub const WRAP_LITERAL: u32 = 8;
/// String id 4: one bare number (the encoding `(4, 1, n)`).
pub const BARE_NUMBER: u32 = 4;
/// String id `0x35b`: the range `a-b` (the encoding `(0x35b, 1, a, 2, b)`).
pub const NUMBER_RANGE: u32 = 0x35b;
/// The colour a scaling number opens with: the client's literal.
pub const SCALING_OPEN: &str = "<c=#8fff8f>";
/// Its close.
pub const SCALING_CLOSE: &str = "</c>";

/// The value at `rank`, linear between `lo` (rank 0) and `hi` (rank 15),
/// negative results clamped to 0.
///
/// `(hi - lo) * rank` wraps in 32 bits, rounds to `f32`, is divided by 15.0,
/// rounds to `f32` again, then rounds half away from zero; `+ lo` wraps.
#[must_use]
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "the client's i32 -> f32 (nearest) and the truncation of a \
              whole number whose magnitude is at most 2^31 / 15"
)]
pub fn skill_param_value(rank: u32, lo: u32, hi: u32) -> u32 {
    let lo = lo.cast_signed();
    let product = hi
        .cast_signed()
        .wrapping_sub(lo)
        .wrapping_mul(rank.cast_signed());
    let scaled = (product as f32 / PARAM_TOP_RANK).round() as i32;
    scaled.wrapping_add(lo).max(0).cast_unsigned()
}

/// A parameter as coded text.
///
/// Coloured iff the parameter scales (`lo != hi`); a range `a-b` iff the two
/// ranks give different values, else the single value.
#[must_use]
pub fn encode_skill_param(lo: u32, hi: u32, rank_a: u32, rank_b: u32) -> CodedString {
    let a = skill_param_value(rank_a, lo, hi);
    let b = skill_param_value(rank_b, lo, hi);
    let scales = lo != hi;
    let mut out = CodedString::default();
    if scales {
        cat(
            &mut out,
            encode(WRAP_LITERAL, vec![literal(LITERAL1, SCALING_OPEN)]),
        );
    }
    if a == b {
        cat(&mut out, encode(BARE_NUMBER, vec![num(NUM1, b)]));
    } else {
        cat(
            &mut out,
            encode(NUMBER_RANGE, vec![num(NUM1, a), num(NUM2, b)]),
        );
    }
    if scales {
        cat(
            &mut out,
            encode(WRAP_LITERAL, vec![literal(LITERAL1, SCALING_CLOSE)]),
        );
    }
    out
}
