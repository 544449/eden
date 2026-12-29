use super::{CURVATURE, MAX_CURVATURE, Projectile};

/// A flat line list from `from` to `to` at `height`, `count` points.
fn flat(from: [f32; 2], to: [f32; 2], height: f32, count: u8) -> Vec<[f32; 3]> {
    let last = f32::from(count.saturating_sub(1));
    (0..count)
        .map(|i| {
            let share = f32::from(i) / last;
            [
                from[0] + (to[0] - from[0]) * share,
                from[1] + (to[1] - from[1]) * share,
                height,
            ]
        })
        .collect()
}

fn near(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b).all(|(p, q)| (p - q).abs() < 1e-2)
}

/// **A NEW PROJECTILE'S PARABOLA**: it leaves the start, arrives at the end at
/// `T`, its height bulges up (the game's `−Z`) by `720 t (T − t)` over flat
/// ground, and it is gone after `T`. Fails on the end missed, the bulge's sign
/// or size wrong, a flight that never ends.
#[test]
fn a_flat_flight_is_the_720_parabola_from_start_to_end() {
    let (start, end, flight) = ([0.0, 0.0, -50.0], [600.0, 0.0, -24.0], 0.5);
    let line = flat([0.0, 0.0], [600.0, 0.0], 0.0, 5);
    let mut p = Projectile::launch(start, end, flight, &line).expect("launched");
    assert!(near(p.position(0.0), start));
    assert!(near(p.position(flight), end));
    let mid = p.position(flight / 2.0);
    let chord = f32::midpoint(start[2], end[2]);
    let bulge = CURVATURE * (flight / 2.0) * (flight / 2.0);
    assert!((mid[2] - (chord - bulge)).abs() < 1e-2, "{mid:?}");
    assert!(p.advance(flight));
    assert!(!p.advance(0.01), "gone after T");
}

/// **THE TERRAIN FIT**: a ridge above the 720 arc raises the quadratic term
/// until the arc clears it (capped at 7200); a short flight is not fitted.
/// Fails on the fit skipped, or applied at `T <= 0.25`.
#[test]
fn a_ridge_raises_the_arc_over_it() {
    let (start, end) = ([0.0, 0.0, 0.0], [1000.0, 0.0, 0.0]);
    let ridge = vec![[0.0, 0.0, 0.0], [500.0, 0.0, -500.0], [1000.0, 0.0, 0.0]];
    let p = Projectile::launch(start, end, 1.0, &ridge).expect("launched");
    let over = p.position(0.5);
    assert!(over[2] <= -500.0 + 1e-2, "clears the ridge: {over:?}");
    assert!(p.curvature > CURVATURE && p.curvature <= MAX_CURVATURE);
    let short = Projectile::launch(start, end, 0.25, &ridge).expect("launched");
    assert!(
        (short.curvature - CURVATURE).abs() < f32::EPSILON,
        "not fitted"
    );
}

/// **WHAT A NEW PROJECTILE REFUSES**: a zero flight, a range under 12 or over
/// 5000, an infinite end, no line. Fails when any of them launches.
#[test]
fn degenerate_launches_are_refused() {
    let line = flat([0.0, 0.0], [100.0, 0.0], 0.0, 2);
    let start = [0.0, 0.0, 0.0];
    assert!(Projectile::launch(start, [100.0, 0.0, 0.0], 0.0, &line).is_none());
    assert!(Projectile::launch(start, [10.0, 0.0, 0.0], 1.0, &line).is_none());
    assert!(Projectile::launch(start, [6000.0, 0.0, 0.0], 1.0, &line).is_none());
    assert!(Projectile::launch(start, [f32::INFINITY, 0.0, 0.0], 1.0, &line).is_none());
    assert!(Projectile::launch(start, [100.0, 0.0, 0.0], 1.0, &[]).is_none());
    assert!(Projectile::launch(start, [100.0, 0.0, 0.0], 1.0, &line).is_some());
}

/// **THE FRAME**: a level flight's model `+y` points along the velocity and
/// `+z` stays world `+Z` (down), as an agent's facing. Fails on the axes
/// swapped or the arc's tangent ignored. The axis map is assumed.
#[test]
fn the_frame_faces_along_the_tangent() {
    let line = flat([0.0, 0.0], [0.0, 400.0], 0.0, 2);
    let mut p = Projectile::launch([0.0, 0.0, 0.0], [0.0, 400.0, 0.0], 1.0, &line).expect("ok");
    p.advance(0.5);
    let rows = p.frame();
    // Mid-flight the tangent is level: forward +y, model z down.
    assert!((rows[1][1] - 1.0).abs() < 1e-3, "{rows:?}");
    assert!((rows[2][2] - 1.0).abs() < 1e-3, "{rows:?}");
    p.advance(-0.4);
    let rising = p.frame();
    assert!(rising[2][1] < 0.0, "climbing: forward has −z: {rising:?}");
}

/// The arrow zip's value is
/// `max(int((flight - 0.22) * 1000), 100)`, its point 0.9 of the line, its
/// flags 1 (0x2001 local), its file the `.dat` name's.
#[test]
fn the_arrow_zip_is_the_clients() {
    use super::{ARROW_ZIP_SOUND, arrow_zip_at, arrow_zip_flags, arrow_zip_value};
    assert_eq!(arrow_zip_value(0.72), 500);
    assert_eq!(arrow_zip_value(0.3), 100, "79 reads 100");
    assert_eq!(arrow_zip_value(1.22), 1000);
    assert_eq!(
        arrow_zip_at([0.0, 0.0, 0.0], [10.0, -20.0, 30.0]),
        [9.0, -18.0, 27.0]
    );
    assert_eq!((arrow_zip_flags(false), arrow_zip_flags(true)), (1, 0x2001));
    assert_eq!(
        ARROW_ZIP_SOUND,
        crate::agent_model::cast::dat_name([0x9d39, 0x0104])
    );
}
