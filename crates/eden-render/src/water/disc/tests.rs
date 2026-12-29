use super::{
    DISC_INDICES, DISC_RINGS, DISC_SEGMENTS, DISC_TRIANGLES, DISC_VERTICES, EnvironmentMeshError,
    PlanePlacement, VERTEX_STRIDE, WaterBob, build_water_disc,
};

/// The disc's vertices as `[f32; 3]` positions, decoded back out of the
/// packed block — so the test reads what a GPU would, not what the builder
/// intended.
fn positions(bytes: &[u8]) -> Vec<[f32; 3]> {
    bytes
        .as_chunks::<{ VERTEX_STRIDE as usize }>()
        .0
        .iter()
        .map(|v| {
            let mut out = [0.0_f32; 3];
            for (axis, slot) in out.iter_mut().enumerate() {
                let at = axis.saturating_mul(4);
                let mut buf = [0u8; 4];
                buf.copy_from_slice(v.get(at..at.saturating_add(4)).unwrap_or(&[0; 4]));
                *slot = f32::from_le_bytes(buf);
            }
            out
        })
        .collect()
}

fn indices(bytes: &[u8]) -> Vec<u16> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| u16::from_le_bytes([*p.first().unwrap_or(&0), *p.get(1).unwrap_or(&0)]))
        .collect()
}

fn game_disc(radius: f32) -> super::WaterDisc {
    let placement = PlanePlacement::game_water(0.0).expect("a finite plane z");
    build_water_disc(radius, &placement).expect("a positive radius")
}

/// The counts the disc's model build produces, asserted as *derived* values so a
/// change to `DISC_RINGS` or `DISC_SEGMENTS` cannot silently keep them.
#[test]
fn the_disc_has_the_clients_vertex_and_index_counts() {
    assert_eq!(DISC_VERTICES, 385);
    assert_eq!(DISC_TRIANGLES, 714);
    assert_eq!(DISC_INDICES, 2142);

    let disc = game_disc(1000.0);
    assert_eq!(disc.desc().vertex_count, 385);
    assert_eq!(disc.desc().index_count, 2142);
    assert_eq!(
        disc.vertices().len(),
        385 * usize::from(VERTEX_STRIDE),
        "the packed block must hold exactly 385 vertices of 24 bytes"
    );
    assert_eq!(disc.indices().len(), 2142 * 2);
}

/// Every index addresses a vertex that exists. Cheap, and the one check
/// that catches a band-loop bound written against `DISC_SEGMENTS` instead
/// of `DISC_SEGMENTS - 1`.
#[test]
fn every_index_is_in_range() {
    let disc = game_disc(1000.0);
    let max = indices(disc.indices())
        .into_iter()
        .max()
        .expect("2142 indices");
    assert_eq!(
        u32::from(max),
        DISC_VERTICES - 1,
        "the largest index must be exactly the last vertex: below it and \
         the outermost ring is never drawn, above it and the draw reads \
         out of bounds"
    );
}

/// The outermost ring sits at exactly the requested radius, and the ring
/// spacing is quadratic rather than linear.
///
/// A linear law would put ring 8 at `8/15 = 0.533` of the radius; the
/// client's puts it at `0.284`. The two differ by a factor of nearly two,
/// so this distinguishes them rather than merely checking an endpoint.
#[test]
fn the_ring_radii_follow_the_clients_quadratic_law() {
    let radius = 1000.0_f32;
    let disc = game_disc(radius);
    let positions = positions(disc.vertices());

    let ring_radius = |ring: u32| {
        let at = 1 + (ring * DISC_SEGMENTS) as usize;
        let p = positions.get(at).copied().unwrap_or([0.0; 3]);
        p[0].hypot(p[1])
    };

    assert!(
        (ring_radius(DISC_RINGS - 1) - radius).abs() < 0.01,
        "ring 15 must sit at exactly the requested radius"
    );
    let expected = (8.0_f32 / 15.0) * (8.0 / 15.0) * radius;
    assert!(
        (ring_radius(8) - expected).abs() < 0.01,
        "ring 8 must be at (8/15)^2 of the radius, not 8/15 of it"
    );
    assert!(
        ring_radius(0).abs() < f32::EPSILON,
        "ring 0 is degenerate: the client emits it at radius zero"
    );
}

/// Segment 23 duplicates segment 0, because the angle divisor is 23.
///
/// This is the property that makes a band 23 quads wide instead of 24. A
/// divisor of `DISC_SEGMENTS` would put segment 23 at `2π · 23/24` and
/// leave a wedge of the disc missing.
#[test]
fn the_last_segment_of_a_ring_duplicates_the_first() {
    let disc = game_disc(1000.0);
    let positions = positions(disc.vertices());
    // Ring 15, the outermost, where any angular error is largest.
    let base = 1 + ((DISC_RINGS - 1) * DISC_SEGMENTS) as usize;
    let first = positions.get(base).copied().unwrap_or([0.0; 3]);
    let last = positions
        .get(base + (DISC_SEGMENTS - 1) as usize)
        .copied()
        .unwrap_or([1.0; 3]);
    for axis in 0..3 {
        assert!(
            (first[axis] - last[axis]).abs() < 0.01,
            "segment 23 must land back on segment 0; it is at {last:?} \
             against {first:?}"
        );
    }
}

/// **The stored normal is not `cross(axis_u, axis_v)`, and this measures
/// which way each points rather than asserting a convention.**
///
/// Under the game's own placement the parameterisation's cross product is
/// `+Z` while every stored normal is `−Z`. A builder that derived the
/// normal would therefore light the whole surface from underneath, on a
/// mesh whose silhouette is correct — which is exactly the class of defect
/// invisible to a relative check.
#[test]
fn the_stored_normal_is_not_the_parameterisation_cross_product() {
    let placement = PlanePlacement::game_water(0.0).expect("a finite plane z");
    let derived = super::cross([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
    let stored = placement.normal();
    // Compared component-wise against a tolerance rather than with
    // `assert_eq!` on the arrays: the workspace bans strict float equality,
    // and the comparison that matters here is the SIGN, not the last bit.
    for axis in 0..3 {
        let d = derived.get(axis).copied().unwrap_or(0.0);
        let s = stored.get(axis).copied().unwrap_or(0.0);
        let want_derived = if axis == 2 { 1.0 } else { 0.0 };
        let want_stored = if axis == 2 { -1.0 } else { 0.0 };
        assert!(
            (d - want_derived).abs() < f32::EPSILON,
            "cross(axis_u, axis_v) must be +Z, found {derived:?}"
        );
        assert!(
            (s - want_stored).abs() < f32::EPSILON,
            "the client stores the negation of its own parameterisation's \
             cross product; deriving the normal here would point it at the \
             sea floor. found {stored:?}"
        );
    }

    // And every vertex in the block carries it, not just the placement.
    let disc = build_water_disc(500.0, &placement).expect("a positive radius");
    for vertex in disc.vertices().as_chunks::<{ VERTEX_STRIDE as usize }>().0 {
        let mut buf = [0u8; 4];
        buf.copy_from_slice(vertex.get(20..24).unwrap_or(&[0; 4]));
        assert!(
            (f32::from_le_bytes(buf) + 1.0).abs() < f32::EPSILON,
            "every water vertex's normal z must be -1"
        );
    }
}

/// The placement is honoured rather than assumed: a disc built in the XZ
/// plane lies in XZ.
#[test]
fn the_disc_follows_the_supplied_placement() {
    let placement = PlanePlacement::new(
        [10.0, 20.0, 30.0],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, -1.0, 0.0],
    )
    .expect("a well-formed placement");
    let disc = build_water_disc(100.0, &placement).expect("a positive radius");
    for p in positions(disc.vertices()) {
        assert!(
            (p[1] - 20.0).abs() < f32::EPSILON,
            "every vertex must stay on the placement's plane, found {p:?}"
        );
    }
    let (min, max) = disc.bounds();
    assert!((min[1] - 20.0).abs() < f32::EPSILON);
    assert!((max[1] - 20.0).abs() < f32::EPSILON);
}

#[test]
fn a_bad_radius_or_placement_is_refused() {
    let placement = PlanePlacement::game_water(0.0).expect("a finite plane z");
    for bad in [0.0_f32, -1.0, f32::NAN, f32::INFINITY] {
        assert_eq!(
            build_water_disc(bad, &placement).unwrap_err(),
            EnvironmentMeshError::RadiusNotPositive,
            "radius {bad} must be refused"
        );
    }
    assert_eq!(
        PlanePlacement::new([0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 0.0, -1.0])
            .unwrap_err(),
        EnvironmentMeshError::PlacementDegenerate
    );
    assert_eq!(
        PlanePlacement::new([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0; 3]).unwrap_err(),
        EnvironmentMeshError::NormalZero
    );
    assert_eq!(
        PlanePlacement::game_water(f32::NAN).unwrap_err(),
        EnvironmentMeshError::PlacementNotFinite
    );
}

/// At phase zero the sum is zero, so the surface sits at `-base_height`.
#[test]
fn a_fresh_bob_puts_the_surface_at_minus_base_height() {
    let bob = WaterBob::new();
    assert!(bob.sum().abs() < f32::EPSILON);
    let z = bob.sea_level(1200.0, 16.0);
    assert!(
        (z + 1200.0).abs() < f32::EPSILON,
        "with no bob the plane is at -base_height, found {z}"
    );
}

/// The bob is bounded by `2 · (0.75 + 0.5 + 0.25) · amplitude`, and the
/// fourth term contributes nothing to that bound.
///
/// Swept rather than spot-checked: a wrong weight or a wrong rate shows up
/// as an excursion past the bound somewhere in the cycle, and a single
/// sample would miss it.
#[test]
fn the_bob_stays_within_its_weighted_bound() {
    let amplitude = 16.0_f32;
    let bound = 2.0 * 1.5 * amplitude;
    let mut bob = WaterBob::new();
    let mut reached = 0.0_f32;
    for _ in 0..20_000 {
        bob.advance(0.001);
        let excursion = (bob.sea_level(0.0, amplitude)).abs();
        assert!(
            excursion <= bound + 1e-3,
            "the bob left its weighted bound: {excursion} > {bound}"
        );
        reached = reached.max(excursion);
    }
    assert!(
        reached > 0.5 * bound,
        "the sweep never got near the bound ({reached} of {bound}), so it \
         would pass with the weights zeroed"
    );
}

/// Every phase stays in `[0, 2π)` under the step sizes a frame produces,
/// and the one-sided wrap is reproduced rather than a remainder.
#[test]
fn the_phase_wrap_is_the_clients_one_sided_subtraction() {
    let mut bob = WaterBob::new();
    for _ in 0..10_000 {
        bob.advance(1.0 / 60.0);
        for phase in bob.phases() {
            assert!(
                (0.0..WaterBob::WRAP).contains(&phase),
                "a phase left [0, 2pi): {phase}"
            );
        }
    }
    // And the one-sided wrap's own signature: a step larger than 2*pi
    // leaves the fastest phase OUT of range, where a remainder would not.
    let mut jumped = WaterBob::new();
    jumped.advance(10.0);
    assert!(
        jumped.phases()[3] >= WaterBob::WRAP,
        "a 10 s step advances phase 3 by ~45.9 rad; the client subtracts \
         2pi once, so it must still be out of range here"
    );
}
