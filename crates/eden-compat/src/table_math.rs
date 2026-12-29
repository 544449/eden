//! The client's hand-rolled reciprocal,
//! reciprocal-square-root and square-root: 256-entry integer table lookups
//! with **no** Newton-Raphson refinement step, and **no** floating-point
//! operation anywhere in the computation. They operate on the raw `f32` bit
//! pattern; every input, including zero, subnormals, infinities and NaNs,
//! produces a defined output, as the client does.
//!
//! # Sources
//!
//! All three are the client's:
//!
//! - `table_inv`. Cross-checked against
//!   `OpenTyria`'s `code/GmPaths.c` `PathReciproc` (Unlicense / public
//!   domain): same table, same formula, including the `0x817FFFFF` constant.
//! - `table_sqrt`. Cross-checked against
//!   `OpenTyria`'s `PathSqrt`: same table, same formula.
//! - `table_inv_sqrt`, the client's own. **No independent second source**:
//!   `OpenTyria`'s `GmPaths.c` has no inverse-square-root-shaped function.
//!
//! # The tables
//!
//! The three 256-entry tables are COMPUTED at first use from the formulas
//! below, not stored. They reproduce, all 768 entries exactly, the
//! client's tables, which `OpenTyria`'s `GmPaths.c` (`PathReciproc`,
//! `PathSqrt`) embeds for two of them; the test
//! `the_computed_tables_hash_as_the_expected_ones` pins their hash.
//! Entry `i`, wrapping `u32` sums, each `f32` the nearest to an
//! `f64` result:
//!
//! - reciprocal: `bits(1 / (1 + (i + 0.5) / 256)) + 0xC100_0000`.
//! - square root / inverse square root: `x` = the `f32` with exponent 127 when
//!   `i >= 128` else 128, mantissa `(i & 0x7F) << 16 | 0xFFFF`;
//!   `bits(sqrt(x))` + `0xC080_0000` (`i < 128`) or `0xC100_0000`, and
//!   `bits(1 / sqrt(x))` + `0xC180_0000` (`i < 128`) or `0xC100_0000`.

// Table indices below are always in 0..=255 (proven by the surrounding
// mask/shift arithmetic, not by anything clippy's `indexing_slicing` lint can
// see), and the combining arithmetic is deliberately modular -- it reproduces
// 32-bit wraparound, not an accident to be guarded against. Both properties
// hold for the whole module, so both lints are silenced here once rather than
// at every call site, matching the precedent set in `eden-core`'s `cursor.rs`
// of documenting an invariant instead of restructuring around a lint that
// cannot see it.
#![allow(clippy::indexing_slicing)]

use std::sync::LazyLock;

/// The reciprocal table, indexed by the top 8 bits of the 23-bit
/// mantissa (module docs, "The tables").
static MATH_INV_TABLE: LazyLock<[u32; 256]> = LazyLock::new(|| {
    std::array::from_fn(|i| {
        let mid = (f64::from(u32::try_from(i).unwrap_or(0)) + 0.5) / 256.0;
        #[allow(
            clippy::cast_possible_truncation,
            reason = "the nearest f32, as the table holds"
        )]
        let r = (1.0 / (1.0 + mid)) as f32;
        r.to_bits().wrapping_add(0xC100_0000)
    })
});

/// The `f32` a root table's entry `i` is the root of: bit 7 of `i` the
/// exponent's low bit (set: `[1, 2)`, clear: `[2, 4)`), the low 7 bits the
/// mantissa's top, the rest of the mantissa ones.
fn root_operand(i: usize) -> f64 {
    let i = u32::try_from(i).unwrap_or(0);
    let exponent: u32 = if i >> 7 == 0 { 128 } else { 127 };
    f64::from(f32::from_bits(exponent << 23 | (i & 0x7F) << 16 | 0xFFFF))
}

/// A root table: `f(root_operand(i))`'s nearest `f32` bits plus `low` for
/// `i < 128`, `0xC100_0000` above.
fn root_table(f: fn(f64) -> f64, low: u32) -> [u32; 256] {
    std::array::from_fn(|i| {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "the nearest f32, as the table holds"
        )]
        let r = f(root_operand(i)) as f32;
        r.to_bits()
            .wrapping_add(if i < 128 { low } else { 0xC100_0000 })
    })
}

/// The inverse-square-root table, indexed by bits 16..=23 of the operand (exponent
/// LSB + top mantissa bits). See [`table_inv_sqrt`] for the corroboration
/// caveat.
static MATH_INV_SQRT_TABLE: LazyLock<[u32; 256]> =
    LazyLock::new(|| root_table(|x| 1.0 / x.sqrt(), 0xC180_0000));

/// The square-root table, indexed as [`MATH_INV_SQRT_TABLE`].
static MATH_SQRT_TABLE: LazyLock<[u32; 256]> = LazyLock::new(|| root_table(f64::sqrt, 0xC080_0000));

/// The client's `1/x` by table lookup:
///
/// ```text
/// idx  = (bits(x) & 0x007FFFFF) >> 15        // top 8 bits of the mantissa
/// base = (bits(x) & 0xFF800000) + 0x817FFFFF // sign+exponent byte, offset
/// result = table[idx] - base                 // wrapping u32 arithmetic
/// ```
///
/// No zero check, no Newton-Raphson step: `table_inv(0.0)` and
/// `table_inv(f32::INFINITY)` both return whatever the table produces, matching
/// the client (including `AGENT_INVALID_POSITION`
/// arithmetic).
#[must_use]
pub fn table_inv(x: f32) -> f32 {
    f32::from_bits(table_inv_bits(x.to_bits()))
}

fn table_inv_bits(x: u32) -> u32 {
    let idx = u8::try_from((x & 0x007f_ffff) >> 15).unwrap_or(0);
    let base = (x & 0xff80_0000).wrapping_add(0x817f_ffff);
    MATH_INV_TABLE[usize::from(idx)].wrapping_sub(base)
}

/// The client's `1/sqrt(x)` by table lookup:
///
/// ```text
/// idx    = (bits(x) >> 16) & 0xFF          // exponent LSB + top mantissa bits
/// result = table[idx] - ((bits(x) >> 24) << 23) + 0x5E800000
/// ```
///
/// The client calls this on a possibly-zero direction vector with no guard;
/// `table_inv_sqrt(0.0)` reproduces whatever bit pattern that produces rather
/// than panicking or special-casing it.
#[must_use]
pub fn table_inv_sqrt(x: f32) -> f32 {
    f32::from_bits(table_inv_sqrt_bits(x.to_bits()))
}

fn table_inv_sqrt_bits(x: u32) -> u32 {
    let idx = u8::try_from((x >> 16) & 0xff).unwrap_or(0);
    let shifted = (x >> 24).wrapping_shl(23);
    MATH_INV_SQRT_TABLE[usize::from(idx)]
        .wrapping_sub(shifted)
        .wrapping_add(0x5e80_0000)
}

/// The client's `sqrt(x)` by table lookup:
///
/// ```text
/// idx    = (bits(x) >> 16) & 0xFF
/// result = table[idx] + ((bits(x) >> 24) + 0x3F) * 0x800000
/// ```
///
/// This is the *only* other real square root the simulation performs, next
/// to the three real square roots in the high-quality vector scale; every other
/// place a root would appear, a squared comparison is used instead
/// ([`crate::within_range_sq`]). No sign check: a negative `x` still produces a
/// table result, because the client does too.
#[must_use]
pub fn table_sqrt(x: f32) -> f32 {
    f32::from_bits(table_sqrt_bits(x.to_bits()))
}

fn table_sqrt_bits(x: u32) -> u32 {
    let idx = u8::try_from((x >> 16) & 0xff).unwrap_or(0);
    let exponent_term = (x >> 24).wrapping_add(0x3f).wrapping_mul(0x0080_0000);
    MATH_SQRT_TABLE[usize::from(idx)].wrapping_add(exponent_term)
}

/// The client's float-to-unsigned floor:
/// `floor` in `f64`, then a 64-bit truncation, low 32 bits. NaN, infinity and
/// anything at or past `2^63` give `0`. The client requires `v >= 0`; Eden
/// returns `0` for a negative `v` (its `floor` is negative and the conversion
/// range check fails).
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the low word of the client's 64-bit truncation"
)]
pub fn f32_to_u32_floor(v: f32) -> u32 {
    let f = f64::from(v).floor();
    if (0.0..9_223_372_036_854_775_808.0).contains(&f) {
        (f as i64) as u32
    } else {
        0
    }
}

/// The client's float-to-unsigned ceil: `ceil` stored as `f32`, then a 64-bit
/// truncation, low 32 bits — NaN, infinity and anything at or past `2^63` give
/// `0`. The client requires `v > -1.0` (ordered: NaN asserts); Eden returns `0`
/// there.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the client's f32 store, then the low word of its 64-bit truncation"
)]
pub fn f32_to_u32_ceil(v: f32) -> u32 {
    let c = f64::from(f64::from(v).ceil() as f32);
    if (0.0..9_223_372_036_854_775_808.0).contains(&c) {
        (c as i64) as u32
    } else {
        0
    }
}

/// A 32-bit truncation: toward zero; NaN and anything outside `i32` give
/// `i32::MIN`.
#[allow(
    clippy::cast_possible_truncation,
    reason = "range-checked: the client's in-range truncation"
)]
fn truncate_to_i32(v: f32) -> i32 {
    let v = f64::from(v);
    if (-2_147_483_648.0..2_147_483_648.0).contains(&v) {
        v as i32
    } else {
        i32::MIN
    }
}

/// The client's float-to-int: `round` (half away from zero), then a 32-bit
/// truncation. NaN and out-of-range give `i32::MIN`. The mission-map knots
/// (`eden_client::maps::transform::KnotPos`).
#[must_use]
pub fn f32_to_i32(v: f32) -> i32 {
    truncate_to_i32(v.round())
}

/// The client's float-to-int floor: `floor` stored as `f32`, then a 32-bit
/// truncation. NaN and out-of-range give `i32::MIN`. The cell rectangle's high
/// ends ([`crate::collision::cell_rect`]).
#[must_use]
pub fn f32_to_i32_floor(v: f32) -> i32 {
    truncate_to_i32(v.floor())
}

/// The client's float-to-int ceil: `ceil` stored as `f32`, then a 32-bit
/// truncation. NaN and out-of-range give `i32::MIN`. The cell rectangle's low
/// ends.
#[must_use]
pub fn f32_to_i32_ceil(v: f32) -> i32 {
    truncate_to_i32(v.ceil())
}

/// The client's float-to-unsigned: `roundf`, half away from
/// zero, then a 64-bit truncation, low 32 bits (NaN, infinity and anything at
/// or past `2^63` → `0`). The client requires `v >= -0.5`.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the low word of the client's 64-bit truncation"
)]
pub fn f32_to_u32(v: f32) -> u32 {
    let r = f64::from(v.round());
    if r.abs() < 9_223_372_036_854_775_808.0 {
        (r as i64) as u32
    } else {
        0
    }
}

#[cfg(test)]
mod tests;
