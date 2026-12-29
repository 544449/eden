//! The client's evaluation model on the game thread, and the squared-distance
//! primitive it feeds.
//!
//! **Precision:** on the client's game thread every add, subtract, multiply, divide and
//! square root rounds its result to a 24-bit significand -- `f32` arithmetic, one
//! rounding per operation.
//!
//! The one difference from Rust `f32` arithmetic is the exponent range: the
//! client keeps a wider exponent, so an intermediate that would overflow or
//! underflow `f32` does not. No routine here reaches that range on game data.
//!
//! # No FMA contraction
//!
//! Rust does not fuse a separate `*` and `+` into `mul_add` by default, and
//! this crate must not do it by hand: `mul_add` rounds once where the client
//! rounds twice. There is no `mul_add` call anywhere in this crate; keep it
//! that way.

/// `dx*dx + dy*dy`, one rounding per operation -- as in the client's movement
/// code.
#[must_use]
pub fn magnitude_sq(dx: f32, dy: f32) -> f32 {
    dx * dx + dy * dy
}

/// `x * x`, rounded once -- the `range*range` side of a squared-distance
/// comparison ([`within_range_sq`]).
#[must_use]
pub fn sq(x: f32) -> f32 {
    x * x
}

/// Whether the squared 2D distance `(dx, dy)` is strictly less than `range`
/// squared -- distance and range checks in the client are squared, never
/// rooted. This is the degenerate point-point case of
/// the movement tracker's range-to-segment check:
/// `dx*dx + dy*dy < range*range`, strict `<`.
///
/// Preserve the strict `<` even though the segment case elsewhere in that
/// same routine rejects on `<=` -- the asymmetry is client behaviour, not a
/// typo to "fix" into consistency.
#[must_use]
pub fn within_range_sq(dx: f32, dy: f32, range: f32) -> bool {
    magnitude_sq(dx, dy) < sq(range)
}

#[cfg(test)]
mod tests {
    use super::{magnitude_sq, sq, within_range_sq};

    /// The client's two squares and their sum round after each operation. A
    /// pair where that and "sum in `f64`, round once" disagree. Fails on the
    /// `f64`-accumulating form (it gives `448_437_485_568`).
    #[test]
    fn magnitude_sq_rounds_after_every_operation() {
        let dx = 249_524.0_f32;
        let dy = 621_430.0_f32;
        assert_eq!(
            magnitude_sq(dx, dy).to_bits(),
            448_437_452_800.0_f32.to_bits()
        );
        assert_eq!(magnitude_sq(dx, dy).to_bits(), (sq(dx) + sq(dy)).to_bits());
        assert_ne!(
            magnitude_sq(dx, dy).to_bits(),
            448_437_485_568.0_f32.to_bits(),
            "that is the f64 sum rounded once; the client rounds per operation"
        );
    }

    #[test]
    fn within_range_sq_is_a_strict_euclidean_check() {
        // 3-4-5 triangle: distance is exactly 5.
        assert!(within_range_sq(3.0, 4.0, 5.000_1));
        assert!(!within_range_sq(3.0, 4.0, 4.999_9));
        // At exact equality, dx*dx + dy*dy == range*range, so the strict `<`
        // must reject it -- this is the client's degenerate-case behaviour, not
        // the segment case's `<=`.
        assert!(!within_range_sq(3.0, 4.0, 5.0));
        assert!(within_range_sq(0.0, 0.0, 1.0), "zero distance");
        assert!(!within_range_sq(1.0, 0.0, 0.0), "zero range");
    }
}
