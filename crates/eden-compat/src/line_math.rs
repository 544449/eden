//! Line-line intersection, Eden's one copy of it.
//!
//! **Exact-required.** Its callers include the path walk-and-slide, the
//! path-find point add and the funnel's entry point, and the next-point
//! pick, all
//! inside the bit-exact (movement-feeding) set; its tolerance-permitted callers
//! (the ray tracer, the zone BSP insert, the score
//! history) call the same function.
//!
//! Points and directions are `[x, y]`, as this crate's other
//! routines take `[f32; 3]`; `eden-compat` names no other Eden crate.
//!
//! Corroborated operand for operand by `OpenTyria`'s `FindIntersectionPoint`
//! (`code/GmPaths.c`, Unlicense / public domain). Nothing here derives from
//! GWCA or GWToolbox: no distribution restriction.

/// Where do the infinite lines `a0 + t·ad` and `b0 + u·bd` cross? `Some((t,
/// u))`, or `None` when the determinant is exactly zero.
///
/// ```text
/// denom = ad.x·bd.y − ad.y·bd.x;  if denom == 0: none
/// wy = a0.y − b0.y;  wx = a0.x − b0.x          // both stored as float
/// t = (bd.x·wy − bd.y·wx) / denom;  u = (ad.x·wy − ad.y·wx) / denom
/// ```
///
/// Real divides, not the table reciprocal. The zero test is exact: near-parallel lines
/// give an enormous finite parameter and the callers cope. A NaN input gives
/// `Some` with NaN parameters (`denom == 0.0` is false for NaN).
///
/// **Precision:** `wy` and `wx` are stored as `f32` before the products, and every
/// operation rounds to `f32`: plain `f32` arithmetic in the client's order.
#[must_use]
pub fn intersect_lines(
    a0: [f32; 2],
    ad: [f32; 2],
    b0: [f32; 2],
    bd: [f32; 2],
) -> Option<(f32, f32)> {
    let [a0x, a0y] = a0;
    let [adx, ady] = ad;
    let [b0x, b0y] = b0;
    let [bdx, bdy] = bd;
    let denom = adx * bdy - ady * bdx;
    #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
    if denom == 0.0 {
        return None;
    }
    let wy = a0y - b0y;
    let wx = a0x - b0x;
    let t = (bdx * wy - bdy * wx) / denom;
    let u = (adx * wy - ady * wx) / denom;
    Some((t, u))
}

/// [`intersect_lines`] in `f64`, for the map download bloat's zone
/// BSPs.
///
/// `denom`'s two products and difference are computed in `f64` and stored once
/// as `f32` before the zero test; `wy`, `wx` are stored as `f32`; each
/// numerator's products and difference stay `f64`, are divided by the stored
/// `denom`, and the quotient is stored once.
#[must_use]
#[allow(clippy::cast_possible_truncation, reason = "the client stores an f32")]
pub fn intersect_lines_f64(
    a0: [f32; 2],
    ad: [f32; 2],
    b0: [f32; 2],
    bd: [f32; 2],
) -> Option<(f32, f32)> {
    let [adx, ady] = ad.map(f64::from);
    let [bdx, bdy] = bd.map(f64::from);
    let denom = (adx * bdy - ady * bdx) as f32;
    #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
    if denom == 0.0 {
        return None;
    }
    let wy = f64::from(a0[1] - b0[1]);
    let wx = f64::from(a0[0] - b0[0]);
    let denom = f64::from(denom);
    let t = ((bdx * wy - bdy * wx) / denom) as f32;
    let u = ((adx * wy - ady * wx) / denom) as f32;
    Some((t, u))
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic, clippy::float_cmp)]
mod tests {
    use super::intersect_lines;

    #[test]
    fn exactly_parallel_coincident_and_zero_lines_have_no_intersection() {
        assert!(intersect_lines([0.0, 0.0], [1.0, 0.0], [0.0, 5.0], [2.0, 0.0]).is_none());
        assert!(intersect_lines([1.0, 1.0], [1.0, 1.0], [1.0, 1.0], [1.0, 1.0]).is_none());
        assert!(intersect_lines([0.0, 0.0], [0.0, 0.0], [1.0, 1.0], [1.0, 0.0]).is_none());
    }

    /// `wx`, `wy` are rounded to `f32` before the products. Here
    /// `wx = 1 − 1e-8` and `wy = 1 − 2e-8` both round to `1.0`, so
    /// `t = (wy − wx) / 1` is exactly `0`; kept in `f64` it would be `−1e-8`.
    ///
    /// Fails with `f64` `wx`/`wy`.
    #[test]
    fn the_offsets_are_rounded_to_f32_before_the_products() {
        let (t, u) = intersect_lines([1.0, 1.0], [1.0, 0.0], [1.0e-8, 2.0e-8], [1.0, 1.0])
            .expect("not parallel");
        assert_eq!(t.to_bits(), 0.0_f32.to_bits(), "{t}");
        assert_eq!(u.to_bits(), 1.0_f32.to_bits(), "{u}");
    }

    /// **In the `f64` form (the map bloat) the products, differences and
    /// quotients stay `f64`; `denom`, `wx`, `wy`, `t` and `u` are stored as
    /// `f32`**: equal to that model over a spread of inputs, and different from
    /// the `f32` form on some. `wx`, `wy` round the same in both.
    ///
    /// Fails when `denom` is kept `f64` or a numerator's products are stored
    /// first.
    #[test]
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn the_f64_form_stores_only_where_the_client_does() {
        use super::intersect_lines_f64;
        type V = [f32; 2];
        fn model(a0: V, ad: V, b0: V, bd: V) -> Option<(f32, f32)> {
            let w = |v: f32| f64::from(v);
            let denom = (w(ad[0]) * w(bd[1]) - w(ad[1]) * w(bd[0])) as f32;
            if denom == 0.0 {
                return None;
            }
            let (wy, wx) = (w(a0[1] - b0[1]), w(a0[0] - b0[0]));
            let t = ((w(bd[0]) * wy - w(bd[1]) * wx) / w(denom)) as f32;
            let u = ((w(ad[0]) * wy - w(ad[1]) * wx) / w(denom)) as f32;
            Some((t, u))
        }
        let (t, u) = intersect_lines_f64([1.0, 1.0], [1.0, 0.0], [1.0e-8, 2.0e-8], [1.0, 1.0])
            .expect("not parallel");
        assert_eq!(
            (t.to_bits(), u.to_bits()),
            (0.0_f32.to_bits(), 1.0_f32.to_bits())
        );
        assert!(intersect_lines_f64([0.0, 0.0], [1.0, 0.0], [0.0, 5.0], [2.0, 0.0]).is_none());
        let mut state = 0x1234_5678_u32;
        let mut next = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (f64::from(state >> 8) / f64::from(1_u32 << 24) * 2000.0 - 1000.0) as f32
        };
        let mut differs = 0;
        for _ in 0..4000 {
            let (a0, ad, b0, bd) = (
                [next(), next()],
                [next(), next()],
                [next(), next()],
                [next(), next()],
            );
            let wide = intersect_lines_f64(a0, ad, b0, bd);
            assert_eq!(wide, model(a0, ad, b0, bd), "{a0:?} {ad:?} {b0:?} {bd:?}");
            differs += usize::from(wide != intersect_lines(a0, ad, b0, bd));
        }
        assert!(differs > 0, "the PC = 53 form never differs: no proof");
    }

    #[test]
    fn nan_direction_yields_nan_parameters_rather_than_none() {
        let (t, u) = intersect_lines([0.0, 0.0], [f32::NAN, 0.0], [0.5, -0.5], [0.0, 1.0])
            .expect("NaN denominator does not take the parallel early-out");
        assert!(t.is_nan() && u.is_nan(), "{t} {u}");
    }

    /// `OpenTyria`'s `FindIntersectionPoint`, written independently:
    /// operand order and sign agree, bit for bit in `f32`.
    #[test]
    fn matches_open_tyria_find_intersection_point() {
        type V = [f32; 2];
        fn open_tyria(a0: V, ad: V, b0: V, bd: V) -> Option<(f32, f32)> {
            let d = ad[0] * bd[1] - ad[1] * bd[0];
            if d == 0.0 {
                return None;
            }
            let vx = a0[0] - b0[0];
            let vy = a0[1] - b0[1];
            Some(((bd[0] * vy - bd[1] * vx) / d, (ad[0] * vy - ad[1] * vx) / d))
        }
        let cases: [(V, V, V, V); 4] = [
            ([0.0, 0.0], [1.0, 0.0], [0.5, -0.5], [0.0, 1.0]),
            ([-3.0, 7.0], [2.0, 1.5], [4.0, -1.0], [-1.0, 3.0]),
            ([12.5, -8.25], [-4.0, 9.0], [0.0, 0.0], [7.0, 2.0]),
            ([0.0, 0.0], [1.0, 0.0], [0.0, 5.0], [2.0, 0.0]),
        ];
        for (a0, ad, b0, bd) in cases {
            match (intersect_lines(a0, ad, b0, bd), open_tyria(a0, ad, b0, bd)) {
                (None, None) => {}
                (Some((t1, u1)), Some((t2, u2))) => {
                    assert_eq!((t1.to_bits(), u1.to_bits()), (t2.to_bits(), u2.to_bits()));
                }
                _ => panic!("disagreed on whether an intersection exists"),
            }
        }
    }
}
