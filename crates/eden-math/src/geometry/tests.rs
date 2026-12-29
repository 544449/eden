use super::{
    Circle, Vec2, Vec3, closest_point_to_segment, dist_sq_from_segment_with_t,
    intersect_line_circle, intersect_segments,
};

const fn v2(x: f32, y: f32) -> Vec2 {
    Vec2 { x, y }
}

const fn v3(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3 { x, y, z }
}

// ---- intersect_segments -------------------------------------------------

#[test]
fn segments_intersect_with_closed_ends_and_no_parallel_overlap() {
    // Each row: first segment's start and direction, then the second's.
    let cases = [
        (
            "crossing in the middle",
            [[0.0, 0.0], [1.0, 0.0], [0.5, -0.5], [0.0, 1.0]],
            true,
        ),
        (
            // The crossing point is at t = 2.0 along the first segment.
            "crossing beyond an end",
            [[0.0, 0.0], [1.0, 0.0], [2.0, -0.5], [0.0, 1.0]],
            false,
        ),
        (
            // Rejection is on `< 0` / `> denom`, so the closed bounds include
            // the endpoints: the crossing sits at t = 1.0 and u = 0.0.
            "touching at an endpoint",
            [[0.0, 0.0], [1.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            true,
        ),
        (
            "exactly parallel",
            [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 0.0]],
            false,
        ),
        (
            // The mathematically "right" answer is arguably true -- they
            // overlap along their whole length. The client says false, because
            // `denom` is exactly zero and nothing downstream runs. This is
            // where GWToolbox's `MathUtil::Intersect` returns *true* instead
            // (its coincidence branch), so it is not a substitute.
            "collinear overlapping",
            [[0.0, 0.0], [2.0, 0.0], [1.0, 0.0], [2.0, 0.0]],
            false,
        ),
        (
            // Zero direction makes `denom` zero whatever the other segment is.
            "zero-length first segment",
            [[0.5, 0.5], [0.0, 0.0], [0.0, 0.0], [1.0, 1.0]],
            false,
        ),
        (
            "both degenerate to one point",
            [[1.0, 1.0], [0.0, 0.0], [1.0, 1.0], [0.0, 0.0]],
            false,
        ),
        (
            // Reproduced rather than guarded. `denom == 0.0` is false for NaN
            // so the early-out is skipped; `denom > 0.0` is false so the
            // negative-denominator branch runs; and with both numerators NaN
            // every rejection test in it is false as well, so control falls
            // through to "intersects".
            "all NaN",
            [[f32::NAN; 2]; 4],
            true,
        ),
        (
            // Why the doc comment does not claim "NaN anywhere returns true":
            // `denom` and `na` are NaN -- neither can reject -- but `nb`
            // computes to a clean 0.5, which is `> 0.0` and rejects in the
            // negative-denominator branch.
            "NaN in one direction only",
            [[0.0, 0.0], [f32::NAN, 0.0], [0.5, -0.5], [0.0, 1.0]],
            false,
        ),
    ];
    for (name, [a0, ad, b0, bd], expected) in cases {
        let [a0, ad, b0, bd] = [a0, ad, b0, bd].map(|[x, y]| v2(x, y));
        assert_eq!(intersect_segments(a0, ad, b0, bd), expected, "{name}");
    }
}

#[test]
fn there_is_no_parallelism_epsilon() {
    // Two segments crossing at a hair over 1e-5 radians. The crossing is
    // real and lies inside both segments, so the client reports it.
    //
    // This is the discriminating case against GWToolbox's
    // `MathUtil::Intersect`, which declares any pair with
    // `|denom| < 0.001f` parallel and returns false without looking
    // further. The denominator here is 1e-5 -- two orders of magnitude
    // inside that epsilon -- so the two implementations give opposite
    // answers on a genuine intersection. That is a behavioural
    // difference, not a precision one, and it is why the GWToolbox
    // routine cannot stand in for this one.
    let a0 = v2(0.0, 0.0);
    let ad = v2(1.0, 0.0);
    let b0 = v2(0.0, -5.0e-6);
    let bd = v2(1.0, 1.0e-5);

    let denom = f64::from(ad.x) * f64::from(bd.y) - f64::from(bd.x) * f64::from(ad.y);
    assert!(
        denom.abs() > 0.0,
        "nonzero, so the exact early-out is not taken"
    );
    assert!(denom.abs() < 0.001, "but well inside GWToolbox's epsilon");

    assert!(intersect_segments(a0, ad, b0, bd));
}

#[test]
fn negative_denominator_branch_agrees_with_the_positive_one() {
    // Swapping the two segments negates `denom` and must not change the
    // answer -- that is the whole point of the mirrored comparison set.
    let (a0, ad) = (v2(0.0, 0.0), v2(1.0, 0.0));
    let (b0, bd) = (v2(0.5, -0.5), v2(0.0, 1.0));
    assert_eq!(
        intersect_segments(a0, ad, b0, bd),
        intersect_segments(b0, bd, a0, ad)
    );
}

#[test]
fn infinite_direction_does_not_panic() {
    let _ = intersect_segments(
        v2(0.0, 0.0),
        v2(f32::INFINITY, 0.0),
        v2(0.5, -0.5),
        v2(0.0, 1.0),
    );
}

// ---- dist_sq_from_segment ----------------------------------------------

#[test]
fn distance_and_parameter_are_clamped_to_the_segment() {
    // Each row: point, segment end `b` (from the origin), squared distance, t.
    let cases = [
        ("above the middle", [0.5, 1.0], [1.0, 0.0], 1.0_f32, 0.5_f32),
        ("past the start", [-3.0, 4.0], [1.0, 0.0], 25.0, 0.0),
        ("past the end", [4.0, 3.0], [1.0, 0.0], 18.0, 1.0),
        // `0.0/0.0` is NaN; the client's clamp idiom turns that into t = 0.0,
        // so the answer is the squared distance to `a`. Rust's
        // `clamp(0.0, 1.0)` would have returned NaN here and poisoned the
        // result -- the specific trap the doc comment warns about.
        ("zero-length segment", [3.0, 4.0], [0.0, 0.0], 25.0, 0.0),
        ("on the segment", [0.25, 0.0], [1.0, 0.0], 0.0, 0.25),
    ];
    for (name, [px, py], [bx, by], d_want, t_want) in cases {
        let (d, t) = dist_sq_from_segment_with_t(v2(px, py), v2(0.0, 0.0), v2(bx, by));
        assert_eq!(d.to_bits(), d_want.to_bits(), "{name}: distance {d}");
        assert_eq!(t.to_bits(), t_want.to_bits(), "{name}: t {t}");
    }
}

#[test]
fn nan_point_does_not_panic_and_clamps_its_parameter() {
    let (_, t) = dist_sq_from_segment_with_t(v2(f32::NAN, f32::NAN), v2(0.0, 0.0), v2(1.0, 0.0));
    // NaN numerator -> NaN parameter -> clamped to 0.0 by the idiom.
    assert_eq!(t.to_bits(), 0.0_f32.to_bits());
}

// ---- closest_point_to_segment ------------------------------------------

#[test]
fn closest_point_inside_the_segment_is_interpolated() {
    let got = closest_point_to_segment(v3(0.5, 1.0, 0.0), v3(0.0, 0.0, 0.0), v3(1.0, 0.0, 0.0));
    assert_eq!(got, v3(0.5, 0.0, 0.0));
}

#[test]
fn closest_point_before_the_start_snaps_to_a_verbatim() {
    let a = v3(0.25, 0.5, 0.75);
    let got = closest_point_to_segment(v3(-5.0, 0.5, 0.75), a, v3(1.25, 0.5, 0.75));
    // Snapped, not interpolated: bit-identical to the input endpoint.
    assert_eq!(got.x.to_bits(), a.x.to_bits());
    assert_eq!(got.y.to_bits(), a.y.to_bits());
    assert_eq!(got.z.to_bits(), a.z.to_bits());
}

#[test]
fn closest_point_after_the_end_snaps_to_b_verbatim() {
    let b = v3(1.25, 0.5, 0.75);
    let got = closest_point_to_segment(v3(50.0, 0.5, 0.75), v3(0.25, 0.5, 0.75), b);
    assert_eq!(got.x.to_bits(), b.x.to_bits());
    assert_eq!(got.y.to_bits(), b.y.to_bits());
    assert_eq!(got.z.to_bits(), b.z.to_bits());
}

#[test]
fn coincident_endpoints_return_the_start_point() {
    let a = v3(3.0, -2.0, 9.5);
    assert_eq!(closest_point_to_segment(v3(0.0, 0.0, 0.0), a, a), a);
}

#[test]
fn closest_point_uses_the_z_axis() {
    let got = closest_point_to_segment(v3(0.0, 0.0, 0.5), v3(0.0, 0.0, 0.0), v3(0.0, 0.0, 1.0));
    assert_eq!(got, v3(0.0, 0.0, 0.5));
}

#[test]
fn nan_query_point_returns_the_end_point() {
    // NaN fails `num <= 0.0` and fails `num < den`, so control reaches the
    // final `return b`. Defined, reproducible, and not a panic.
    let b = v3(1.0, 0.0, 0.0);
    let got = closest_point_to_segment(v3(f32::NAN, 0.0, 0.0), v3(0.0, 0.0, 0.0), b);
    assert_eq!(got, b);
}

// ---- intersect_line_circle ---------------------------------------------

/// The line `p + t * d` against a circle of `radius` at the origin.
fn cast(radius: f32, p: Vec2, d: Vec2) -> Option<(f32, f32)> {
    let circle = Circle {
        x: 0.0,
        y: 0.0,
        radius,
    };
    intersect_line_circle(circle, p, d)
}

#[test]
fn line_through_the_centre_of_a_unit_circle() {
    // Along +X from (-2, 0) through the unit circle at the origin: the
    // entry is at t = 1 and the exit at t = 3.
    let (near, far) =
        cast(1.0, v2(-2.0, 0.0), v2(1.0, 0.0)).expect("a line through the centre must hit");
    assert!((near - 1.0).abs() < 1e-6, "{near}");
    assert!((far - 3.0).abs() < 1e-6, "{far}");
}

#[test]
fn a_miss_a_zero_direction_and_nan_inputs_return_none() {
    assert_eq!(cast(1.0, v2(-2.0, 5.0), v2(1.0, 0.0)), None, "a miss");
    assert_eq!(
        cast(1.0, v2(0.0, 0.0), v2(0.0, 0.0)),
        None,
        "zero direction"
    );
    // None rather than NaN roots.
    assert_eq!(
        cast(1.0, v2(f32::NAN, 0.0), v2(1.0, 0.0)),
        None,
        "NaN point"
    );
    assert_eq!(
        cast(f32::NAN, v2(-2.0, 0.0), v2(1.0, 0.0)),
        None,
        "NaN radius"
    );
}

#[test]
fn a_tangent_line_gives_one_repeated_root() {
    let (near, far) = cast(1.0, v2(-2.0, 1.0), v2(1.0, 0.0)).expect("tangent counts as a hit");
    assert!((near - far).abs() < 1e-5, "{near} vs {far}");
}

#[test]
fn zero_radius_circle_is_hit_only_by_a_line_through_its_centre() {
    assert!(cast(0.0, v2(-2.0, 0.0), v2(1.0, 0.0)).is_some());
    assert!(cast(0.0, v2(-2.0, 0.5), v2(1.0, 0.0)).is_none());
}

#[test]
fn a_negative_radius_behaves_like_its_absolute_value() {
    // Only `radius * radius` is ever used, so the sign cannot matter.
    assert_eq!(
        cast(1.0, v2(-2.0, 0.0), v2(1.0, 0.0)),
        cast(-1.0, v2(-2.0, 0.0), v2(1.0, 0.0))
    );
}

#[test]
fn a_line_starting_inside_the_circle_straddles_zero() {
    let (near, far) = cast(2.0, v2(0.0, 0.0), v2(1.0, 0.0)).expect("the origin is inside");
    assert!(near < 0.0, "{near}");
    assert!(far > 0.0, "{far}");
}

#[test]
fn infinite_inputs_do_not_panic() {
    let _ = cast(f32::INFINITY, v2(-2.0, 0.0), v2(1.0, 0.0));
    let _ = cast(1.0, v2(f32::INFINITY, 0.0), v2(1.0, 0.0));
}

#[test]
fn roots_are_ordered_near_before_far() {
    for &(px, py) in &[(-2.0_f32, 0.0_f32), (5.0, 0.5), (0.0, 0.0), (-0.5, -0.75)] {
        if let Some((near, far)) = cast(1.0, v2(px, py), v2(1.0, 0.25)) {
            assert!(near <= far, "({px}, {py}): {near} > {far}");
        }
    }
}
