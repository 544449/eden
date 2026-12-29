use super::{f32_to_u32, f32_to_u32_ceil, table_inv, table_inv_sqrt, table_sqrt};

/// Float to int, round half away from zero (`-312.5` is `-313`); NaN,
/// infinity and `+-2^31` give `i32::MIN`.
#[test]
fn float_to_int_rounds_half_away_from_zero() {
    use super::f32_to_i32;
    assert_eq!(f32_to_i32(2.5), 3);
    assert_eq!(f32_to_i32(-2.5), -3);
    assert_eq!(f32_to_i32(2.4999), 2);
    assert_eq!(f32_to_i32(-312.5), -313);
    assert_eq!(f32_to_i32(f32::NAN), i32::MIN);
    assert_eq!(f32_to_i32(f32::INFINITY), i32::MIN);
    assert_eq!(f32_to_i32(2_147_483_648.0), i32::MIN);
    assert_eq!(f32_to_i32(-2_147_483_648.0), i32::MIN);
}

/// Float-to-int floor and ceil: floor and ceil to `i32`, a whole number stays;
/// NaN, infinity and `2^31` give `i32::MIN`, `-2^31` itself converts.
#[test]
fn float_to_int_floor_and_ceil() {
    use super::{f32_to_i32_ceil, f32_to_i32_floor};
    assert_eq!(f32_to_i32_floor(2.5), 2);
    assert_eq!(f32_to_i32_floor(-2.5), -3);
    assert_eq!(f32_to_i32_floor(3.0), 3);
    assert_eq!(f32_to_i32_ceil(2.5), 3);
    assert_eq!(f32_to_i32_ceil(-2.5), -2);
    assert_eq!(f32_to_i32_ceil(-3.0), -3);
    assert_eq!(f32_to_i32_ceil(f32::NAN), i32::MIN);
    assert_eq!(f32_to_i32_floor(f32::INFINITY), i32::MIN);
    assert_eq!(f32_to_i32_floor(2_147_483_648.0), i32::MIN);
    assert_eq!(f32_to_i32_ceil(-2_147_483_648.0), i32::MIN);
    assert_eq!(f32_to_i32_floor(2_147_483_520.0), 2_147_483_520);
}

/// Float-to-unsigned ceil: up to the next whole number; a whole number stays;
/// `(-1, 0]` is 0; `v <= -1`, NaN and infinity give 0.
#[test]
fn float_to_unsigned_ceil_rounds_up() {
    assert_eq!(f32_to_u32_ceil(2.01), 3);
    assert_eq!(f32_to_u32_ceil(3.0), 3);
    assert_eq!(f32_to_u32_ceil(-0.5), 0);
    assert_eq!(f32_to_u32_ceil(-2.0), 0);
    assert_eq!(f32_to_u32_ceil(f32::NAN), 0);
    assert_eq!(f32_to_u32_ceil(f32::INFINITY), 0);
}

#[test]
fn float_to_unsigned_rounds_half_away() {
    assert_eq!(f32_to_u32(2.5), 3);
    assert_eq!(f32_to_u32(2.4999), 2);
    assert_eq!(f32_to_u32(-0.4), 0);
    assert_eq!(f32_to_u32(f32::INFINITY), 0);
    assert_eq!(f32_to_u32(f32::NAN), 0);
}

/// One row per golden vector: `(name, input bits, expected table_inv bits,
/// expected table_inv_sqrt bits, expected table_sqrt bits)`.
///
/// Expected values were computed independently from the three tables and the
/// formulas in each function's doc comment, not by calling the Rust
/// implementation.
const GOLDEN_VECTORS: &[(&str, u32, u32, u32, u32)] = &[
    ("zero", 0x0000_0000, 0x7EFF_8041, 0x5F34_50FD, 0x1FB5_B99D),
    (
        "neg_zero",
        0x8000_0000,
        0xFEFF_8041,
        0x1F34_50FD,
        0x5FB5_B99D,
    ),
    ("one", 0x3F80_0000, 0x3F7F_8041, 0x3F7F_017F, 0x3F80_7FC0),
    (
        "neg_one",
        0xBF80_0000,
        0xBF7F_8041,
        0xFF7F_017F,
        0x7F80_7FC0,
    ),
    (
        "smallest_denormal",
        0x0000_0001,
        0x7EFF_8041,
        0x5F34_50FD,
        0x1FB5_B99D,
    ),
    (
        "largest_denormal",
        0x007F_FFFF,
        0x7E80_2009,
        0x5F00_0000,
        0x1FFF_FFFF,
    ),
    (
        "pos_inf",
        0x7F80_0000,
        0xFF7F_8041,
        0x1F7F_017F,
        0x5F80_7FC0,
    ),
    (
        "neg_inf",
        0xFF80_0000,
        0x7F7F_8041,
        0xDF7F_017F,
        0x9F80_7FC0,
    ),
    (
        "largest_finite",
        0x7F7F_FFFF,
        0xFF80_2009,
        0x1F80_0000,
        0x5F7F_FFFF,
    ),
    (
        "smallest_neg_finite",
        0xFF7F_FFFF,
        0x7F80_2009,
        0xDF80_0000,
        0x9F7F_FFFF,
    ),
    ("nan", 0x7FC0_0000, 0xFF2A_71DB, 0x1F50_7B1E, 0x5F9D_2CD0),
];

#[test]
fn golden_vectors_match_bit_exactly() {
    for &(name, input_bits, exp_inv, exp_inv_sqrt, exp_sqrt) in GOLDEN_VECTORS {
        let x = f32::from_bits(input_bits);
        assert_eq!(
            table_inv(x).to_bits(),
            exp_inv,
            "table_inv({name}, 0x{input_bits:08X})"
        );
        assert_eq!(
            table_inv_sqrt(x).to_bits(),
            exp_inv_sqrt,
            "table_inv_sqrt({name}, 0x{input_bits:08X})"
        );
        assert_eq!(
            table_sqrt(x).to_bits(),
            exp_sqrt,
            "table_sqrt({name}, 0x{input_bits:08X})"
        );
    }
}

/// Independent reference for [`super::table_inv_bits`], expressed with `i64`
/// arithmetic and a single truncating cast back to `u32` instead of the
/// production code's `wrapping_*` calls, so a mistake in one is unlikely
/// to be mirrored in the other. `as u32` on an `i64` keeps the low 32
/// bits, i.e. reduces mod 2^32 -- exactly `wrapping_sub`'s contract on
/// `u32` -- which is the whole point of writing it this way instead of
/// calling `wrapping_sub` here too.
// Plain `i64` `+`/`-`/`*` below, not `wrapping_*`, is the point of these
// reference functions: an independently-expressed computation that a
// wrapping-arithmetic mistake in the production code is unlikely to
// share. None of these can actually overflow `i64` (every operand is a
// `u32`-derived value, so the largest possible magnitude is on the order
// of 2^33), so there is no real panic risk being waved away.
#[allow(
    clippy::cast_sign_loss,
    clippy::cast_possible_truncation,
    clippy::arithmetic_side_effects
)]
/// The invariant the tables approximate, swept.
///
/// The other tests compare against stored expectations or index the same
/// arrays, so a systematically wrong table passes them. This one does not
/// consult the tables: `table_inv(x)·x ≈ 1`, `table_sqrt(x)² ≈ x`,
/// `table_inv_sqrt(x)²·x ≈ 1`.
///
/// The bound is deliberately loose: these are 256-entry lookup tables with no
/// Newton-Raphson refinement. A single bad entry is off by orders of magnitude,
/// not by a few percent.
#[test]
fn the_tables_satisfy_the_identities_they_approximate() {
    // Every table index is exercised: the functions select an entry from the
    // top mantissa bits, so stepping the mantissa across its range visits
    // all 256 slots, and several exponents confirm the entry is independent
    // of scale.
    const TOLERANCE: f32 = 0.02;

    for exponent in [-8i32, -3, 0, 1, 5, 12] {
        let scale = 2.0f32.powi(exponent);
        for step in 0..=255u32 {
            // 1.0..2.0 across the full mantissa, times the exponent.
            let x = (1.0 + f32::from(u16::try_from(step).unwrap_or(0)) / 256.0) * scale;

            let inv = table_inv(x);
            assert!(
                ((inv * x) - 1.0).abs() < TOLERANCE,
                "table_inv({x}) = {inv}; inv*x = {}, expected ~1",
                inv * x
            );

            let root = table_sqrt(x);
            assert!(
                ((root * root) - x).abs() < TOLERANCE * x,
                "table_sqrt({x}) = {root}; root^2 = {}, expected ~{x}",
                root * root
            );

            let inv_root = table_inv_sqrt(x);
            assert!(
                ((inv_root * inv_root * x) - 1.0).abs() < TOLERANCE,
                "table_inv_sqrt({x}) = {inv_root}; inv_root^2*x = {}, expected ~1",
                inv_root * inv_root * x
            );
        }
    }
}

/// The sweep above must be able to fail: this corrupts one entry (a
/// byte-reversed word) and confirms the identity rejects it.
#[test]
fn the_identity_sweep_rejects_a_corrupted_entry() {
    // Reproduce table_inv's arithmetic against a deliberately damaged table.
    let corrupt = super::MATH_INV_TABLE[128].swap_bytes();
    let x = 1.5f32;
    let bits = x.to_bits();
    let idx = usize::try_from((bits & 0x007f_ffff) >> 15).unwrap_or(0);
    assert_eq!(idx, 128, "1.5 must select the entry being corrupted");

    let base = (bits & 0xff80_0000).wrapping_add(0x817f_ffff);
    let bad = f32::from_bits(corrupt.wrapping_sub(base));

    assert!(
        ((bad * x) - 1.0).abs() >= 0.02,
        "a byte-reversed table entry still satisfied the identity, so the \
         sweep above cannot detect a transcription error: bad*x = {}",
        bad * x
    );
}

/// The computed tables hash as expected: FNV-1a 64 over the 768 entries'
/// little-endian bytes, reciprocal, inverse square root, square root in order.
/// Catches any entry off by one bit, a table swapped or a formula's constant
/// wrong.
#[test]
fn the_computed_tables_hash_as_the_expected_ones() {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for table in [
        &*super::MATH_INV_TABLE,
        &*super::MATH_INV_SQRT_TABLE,
        &*super::MATH_SQRT_TABLE,
    ] {
        for byte in table.iter().flat_map(|v| v.to_le_bytes()) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    assert_eq!(hash, 0x199d_c25b_4879_f086);
}
