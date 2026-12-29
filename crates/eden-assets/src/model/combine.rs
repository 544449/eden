//! The model combiner's group to matrix collapse.
//!
//! A geoset splits into `1..N` **groups**; each group names `1..=4` skeleton
//! transform ids; at draw time each group's `1..=4` world matrices collapse into
//! **one** by componentwise **unweighted arithmetic mean, with no
//! re-orthonormalisation**. Rendering is then a rigid transform per group -- one
//! matrix lookup per vertex, no weights anywhere.
//!
//! This module is the collapse, beside the pose evaluator and the palette that
//! feed it. The *absent* re-orthonormalisation is a game quirk to reproduce, not
//! an approximation to improve: a nlerp or Gram-Schmidt "fix" would be a
//! visible behaviour divergence, and GW1's segmented joints are the correct
//! output. Its exactness is held by the tests below, not by the crate it sits
//! in.
//!
//! # The arithmetic
//!
//! There are **four** cases, `n = 4, 3, 2, 1`:
//!
//! ```text
//! dst[k] = (src0[k] + src1[k] + ... ) * (1/n)   for k in 0..12   // the 3x4
//! n == 1: a raw copy, no arithmetic
//! ```
//!
//! A matrix is three rows of four `f32` with the translation in each row's `.w`;
//! [`Mat3x4`] is those twelve floats.
//!
//! ## The `1/3` constant is the `f32` `1/3`, not the `f64` `1/3`
//!
//! The multiplier is a double whose bits are `0x3FD5555560000000` -- the value
//! of the `f32` nearest `1/3` widened to `f64`, **not** the `f64` nearest `1/3`
//! (`0x3FD5555555555555`). `0.25` and `0.5` are exact in both. The test
//! `the_third_is_the_clients_f32_third_not_the_f64_third` pins it, on an input
//! where the two constants disagree.
//!
//! ## Evaluation model
//!
//! **`f32` per operation** ([`eden_compat::eval`]): every addition rounds to
//! `f32`, and the multiply by the constant rounds once more. The **order** is
//! `((s1 + s0) + s2) + s3` for four sources and `(s1 + s0) + s2` for three,
//! where `sN` is the Nth source id. The first two commute exactly, so both are
//! source order.
//!
//! Assumed: the `(submodel, group)` slot mapping, and that a group's sources
//! are *its own* transform ids.

// Every `f64 -> f32` cast below is the single documented rounding step this
// module reproduces -- the `f32` store -- not an accidental truncation, which
// is what the lint exists to catch.
#![allow(clippy::cast_possible_truncation)]

use eden_compat::Mat3x4;

/// The most transform ids one group may name.
///
/// The collapse has exactly four cases.
pub const MAX_TRANSFORMS_PER_GROUP: usize = 4;

/// `0.25`. Exact in both `f32` and `f64`.
const QUARTER: f64 = 0.25;

/// `1/3`: the `f32` nearest `1/3` widened to `f64`. Written as a bit pattern
/// because the distinction from `1.0 / 3.0` is the whole point and a decimal
/// literal would hide it (module docs).
const THIRD: f64 = f64::from_bits(0x3fd5_5555_6000_0000);

/// `0.5`. Exact in both `f32` and `f64`.
const HALF: f64 = 0.5;

/// Collapse one group's `1..=4` transform matrices into the single matrix its
/// vertices are drawn with.
///
/// Componentwise unweighted mean, no re-orthonormalisation; a one-element
/// group is a **bit-identical copy** rather than a divide by one (module docs).
/// Returns `None` when `sources` is empty or longer than
/// [`MAX_TRANSFORMS_PER_GROUP`];
/// [`super::GroupTable`] has already refused such a geoset at the
/// parser, so this is a second line rather than the first.
#[must_use]
pub fn combine(sources: &[Mat3x4]) -> Option<Mat3x4> {
    let scale = match sources.len() {
        // The `n == 1` case copies the source and performs no arithmetic at all,
        // so this must not fall through to `* 1.0`: it returns the source's own
        // bits.
        1 => return sources.first().copied(),
        2 => HALF,
        3 => THIRD,
        MAX_TRANSFORMS_PER_GROUP => QUARTER,
        _ => return None,
    };

    // Accumulate every component in `f32`, rounding after each addition, in
    // source order (module docs). The first source seeds the sum.
    let (first, rest) = sources.split_first()?;
    let mut acc: Mat3x4 = *first;
    for source in rest {
        for (acc_row, source_row) in acc.iter_mut().zip(source) {
            for (cell, &value) in acc_row.iter_mut().zip(source_row) {
                *cell += value;
            }
        }
    }

    // The multiply by the `double` constant: the product of a 24-bit sum and a
    // 24-bit-significand constant is exact in `f64`, so widening, multiplying
    // and narrowing rounds exactly once.
    let mut out: Mat3x4 = [[0.0; 4]; 3];
    for (out_row, acc_row) in out.iter_mut().zip(&acc) {
        for (cell, &sum) in out_row.iter_mut().zip(acc_row) {
            *cell = (f64::from(sum) * scale) as f32;
        }
    }
    Some(out)
}

/// Collapse a whole geoset's group table: one [`Mat3x4`] per group, in group
/// order.
///
/// `transform_counts` is [`super::GroupTable`]'s `transform_counts`
/// and `transform_ids` its `transform_ids` -- the flattened array in which
/// group `g` owns the slice starting at the sum of the preceding counts.
/// `matrix_of` resolves one transform id to its world matrix, which for a
/// posed skeleton is `|id| pose.matrix(TransformId(id)).map(|m| m.rows)`.
///
/// **The lookup is a parameter rather than a slice** because a
/// `TransformId` indexes the *compacted* palette -- a transform whose bit 28
/// is set contributes to its descendants and occupies no slot -- and only the
/// pose evaluator knows that mapping. This module must not learn it.
///
/// Returns `None` when a count is `0` or above
/// [`MAX_TRANSFORMS_PER_GROUP`], when the counts run past the end of
/// `transform_ids` or leave a tail unconsumed, or when `matrix_of` refuses an
/// id. Each is a geoset/skeleton mismatch the caller must see rather than
/// silently draw at the wrong bone.
pub fn combine_groups<T, F>(
    transform_counts: &[u8],
    transform_ids: &[T],
    mut matrix_of: F,
) -> Option<Vec<Mat3x4>>
where
    T: Copy,
    F: FnMut(T) -> Option<Mat3x4>,
{
    let mut out = Vec::with_capacity(transform_counts.len());
    let mut rest = transform_ids;
    let mut sources = [[[0.0_f32; 4]; 3]; MAX_TRANSFORMS_PER_GROUP];

    for &count in transform_counts {
        let count = usize::from(count);
        if count == 0 || count > MAX_TRANSFORMS_PER_GROUP {
            return None;
        }
        let (ids, tail) = rest.split_at_checked(count)?;
        rest = tail;
        for (slot, &id) in sources.iter_mut().zip(ids) {
            *slot = matrix_of(id)?;
        }
        out.push(combine(sources.get(..count)?)?);
    }

    // A tail the counts do not reach means the two tables disagree.
    if rest.is_empty() { Some(out) } else { None }
}

#[cfg(test)]
mod tests {
    use super::{MAX_TRANSFORMS_PER_GROUP, Mat3x4, combine, combine_groups};

    /// Every component distinct and irrational-looking, so that a wrong
    /// implementation cannot coincide with a right one: `first`, `last`,
    /// `sum`-without-divide and a matrix *product* all disagree with the mean
    /// on every one of the twelve components.
    fn ramp(base: f32) -> Mat3x4 {
        let mut m: Mat3x4 = [[0.0; 4]; 3];
        let mut k = 0.0_f32;
        for row in &mut m {
            for cell in row {
                *cell = base + k * 1.25;
                k += 1.0;
            }
        }
        m
    }

    /// The reference mean, computed the *obvious* way -- `f64` sum divided by
    /// the count -- rather than by calling the module's own constants. A
    /// reference that reused `THIRD` would be the fixture containing the
    /// answer, and would pass under any constant at all.
    fn mean_of(values: &[f32]) -> f32 {
        let sum: f64 = values.iter().copied().map(f64::from).sum();
        let count = f64::from(u32::try_from(values.len()).unwrap());
        (sum / count) as f32
    }

    /// **Four transforms collapse to the componentwise mean.**
    ///
    /// Fails on a fixed `0.5`, on a divide by the wrong count, and on the three
    /// wrong implementations the two-source test names.
    #[test]
    fn four_transforms_collapse_to_the_componentwise_mean() {
        let sources = [ramp(2.0), ramp(100.0), ramp(-7.0), ramp(0.5)];
        let got = combine(&sources).unwrap();

        for (r, got_row) in got.iter().enumerate() {
            for (c, &g) in got_row.iter().enumerate() {
                let column: Vec<f32> = sources
                    .iter()
                    .map(|m| m.get(r).and_then(|row| row.get(c)).copied().unwrap())
                    .collect();
                assert_eq!(g.to_bits(), mean_of(&column).to_bits());
            }
        }
    }

    /// **`1/3` is the `f32` `1/3` widened, not the `f64` `1/3`.**
    ///
    /// The three inputs were found by search: with the sum accumulated in `f32`
    /// they are a case where the two constants give **different `f32` results**,
    /// one ulp apart: `0x4091d136` against `0x4091d135` under `1.0 / 3.0`; an
    /// `f64` accumulator gives `0x4091d138`.
    ///
    /// Fails on `sum * (1.0 / 3.0)` and on an `f64` accumulation -- each lands
    /// on another bit pattern.
    ///
    /// The `assert_ne!` is the control: without it, a test asserting only the
    /// first bit pattern would still pass if the two constants happened to
    /// agree on this input, which is what they do on almost every input.
    #[test]
    fn the_third_is_the_clients_f32_third_not_the_f64_third() {
        let mut a: Mat3x4 = [[0.0; 4]; 3];
        let mut b: Mat3x4 = [[0.0; 4]; 3];
        let mut c: Mat3x4 = [[0.0; 4]; 3];
        a[0][0] = 60.637_188;
        b[0][0] = 115.489_34;
        c[0][0] = -162.456_16;

        let got = combine(&[a, b, c]).unwrap();
        assert_eq!(got[0][0].to_bits(), 0x4091_d136);
        assert_ne!(
            got[0][0].to_bits(),
            0x4091_d135,
            "that is `sum * (1.0 / 3.0)`; the client multiplies by the f32 1/3"
        );
    }

    /// **The sums round to `f32` after every addition**: the collapse's chain
    /// `((s1 + s0) + s2) + s3` rounds at each addition, and only the final
    /// multiply by the constant rounds again.
    ///
    /// The four inputs were found by search: accumulating them left-to-right
    /// in `f32` and then halving twice gives `0xc275567b`, one ulp from the
    /// `f64`-accumulated `0xc275567a`.
    ///
    /// Fails on an `f64` accumulator.
    #[test]
    fn the_sums_round_after_every_addition() {
        let values = [
            -142.297_97_f32,
            -152.883_1_f32,
            -76.607_27_f32,
            126.450_55_f32,
        ];
        let mut sources = [[[0.0_f32; 4]; 3]; 4];
        for (m, &v) in sources.iter_mut().zip(&values) {
            m[0][0] = v;
        }

        let got = combine(&sources).unwrap();
        assert_eq!(got[0][0].to_bits(), 0xc275_567b);
        assert_ne!(
            got[0][0].to_bits(),
            0xc275_567a,
            "that is an f64 accumulator; the client rounds after every add"
        );
    }

    /// **THE COLLAPSE DOES NOT RE-ORTHONORMALISE, AND THAT IS THE POINT.**
    ///
    /// The mean of two rotations a quarter turn apart has rows of length
    /// `sqrt(0.5)`, and GW1's segmented joints are exactly that. A nlerp or
    /// Gram-Schmidt "fix" makes the picture look *better* and is a behaviour
    /// divergence.
    ///
    /// Fails on any normalisation, orthogonalisation, quaternion slerp or polar
    /// decomposition inserted after the mean -- all of which restore the row
    /// length to `1.0` and would fail the first assertion.
    #[test]
    fn the_collapse_does_not_re_orthonormalise() {
        let identity: Mat3x4 = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ];
        let quarter_turn: Mat3x4 = [
            [0.0, -1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ];

        let got = combine(&[identity, quarter_turn]).unwrap();
        let bits = |row: [f32; 4]| row.map(f32::to_bits);
        assert_eq!(bits(got[0]), bits([0.5, -0.5, 0.0, 0.0]));
        assert_eq!(bits(got[1]), bits([0.5, 0.5, 0.0, 0.0]));

        let length = got[0][..3].iter().map(|v| v * v).sum::<f32>().sqrt();
        assert!(
            (length - 1.0).abs() > 0.25,
            "row 0 has length {length}; a collapse that re-orthonormalises \
             would drive it to 1.0, which is a visible behaviour divergence"
        );
    }

    /// There are four cases and no others: a group naming no transform, or
    /// five, is refused.
    ///
    /// Fails on a general `sum / n` that silently accepts any count, and on a
    /// `0` that divides by zero into `NaN`.
    #[test]
    fn a_group_naming_no_transform_or_more_than_four_is_refused() {
        assert_eq!(combine(&[]), None);
        assert_eq!(combine(&[ramp(1.0); MAX_TRANSFORMS_PER_GROUP + 1]), None);
        assert!(combine(&[ramp(1.0); MAX_TRANSFORMS_PER_GROUP]).is_some());
    }

    /// **The flattened walk: group `g` owns the slice at the sum of the
    /// preceding counts, and the groups do not all come out equal.**
    ///
    /// This is the collapse's result in the form a CPU test can reach: three groups
    /// of `1`, `2` and `4` transforms over a six-id table, each resolving to
    /// its own matrices.
    ///
    /// Fails on: a walk that gives every group the first `count` ids (all three
    /// would then share sources), a walk that advances by a fixed stride, and a
    /// collapse applied per *table* rather than per group -- the `assert_ne!`s
    /// catch all three.
    #[test]
    fn the_flattened_table_gives_each_group_its_own_slice() {
        let counts = [1_u8, 2, 4];
        let ids = [0_u32, 1, 2, 3, 4, 5, 6];
        let got = combine_groups(&counts, &ids, |id| {
            #[expect(
                clippy::cast_precision_loss,
                reason = "ids 0..7 are exact in f32; this is test scaffolding"
            )]
            let base = id as f32;
            Some(ramp(base * 10.0))
        })
        .unwrap();

        assert_eq!(got.len(), 3);
        assert_eq!(got[0], ramp(0.0), "group 0 names id 0 alone");
        assert_ne!(got[0], got[1], "each group must collapse its own ids");
        assert_ne!(got[1], got[2]);
        assert_ne!(got[0], got[2]);
        // Group 1 is ids {1, 2}; its mean base is 15.0, which is neither
        // source's, so a "take the first id" walk cannot reach it.
        assert_eq!(got[1], ramp(15.0));
    }

    /// The two tables must agree: counts that overrun the id array, and ids
    /// the counts never reach, are both refused.
    ///
    /// Fails on a walk that saturates at the end of `transform_ids`, and on one
    /// that ignores a tail.
    #[test]
    fn a_group_table_whose_two_halves_disagree_is_refused() {
        let ok = |c: &[u8], i: &[u32]| combine_groups(c, i, |_| Some(ramp(1.0))).is_some();
        assert!(ok(&[2, 1], &[0, 1, 2]));
        assert!(!ok(&[2, 2], &[0, 1, 2]), "counts overrun the id array");
        assert!(!ok(&[2, 1], &[0, 1, 2, 3]), "an id no count reaches");
        assert!(!ok(&[0], &[]), "a group naming no transform");
        assert!(!ok(&[5], &[0, 1, 2, 3, 4]), "a group naming five");
    }

    /// A transform id the pose cannot resolve is a geoset/skeleton mismatch
    /// and must surface, not draw at the identity.
    ///
    /// Fails on a `matrix_of(...).unwrap_or_default()`.
    #[test]
    fn an_unresolvable_transform_id_is_refused() {
        assert_eq!(
            combine_groups(&[1, 1], &[0, 9], |id| (id != 9).then(|| ramp(1.0))),
            None
        );
    }
}
