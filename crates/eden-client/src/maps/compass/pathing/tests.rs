//! The compass's pathing map: the disc clip, the order, and the retail frame cost.

use eden_assets::map::path::Trapezoid;

use super::{PathingMode, SHADOW_DROP, on_compass};
use crate::maps::pathing_overlay::draw::{DrawStyle, PathingDraw};
use crate::maps::pathing_overlay::{HeightSource, PathingOverlay, assemble, plane_mesh};
use crate::maps::transform::{COMPASS_RIM, CompassBasis, GamePos};

const NONE: u32 = Trapezoid::NO_NEIGHBOUR;
const ORIGIN: GamePos = GamePos { x: 0.0, y: 0.0 };

/// An axis-aligned box `[x0, x1] x [y0, y1]`, unlinked.
fn square(x0: f32, x1: f32, y0: f32, y1: f32) -> Trapezoid {
    Trapezoid {
        neighbours: [NONE; 4],
        portals: [Trapezoid::NO_PORTAL; 2],
        x_top_left: x0,
        x_top_right: x1,
        y_top: y1,
        x_bottom_left: x0,
        x_bottom_right: x1,
        y_bottom: y0,
    }
}

/// Plane 0 `ground` and plane 1 `upper`, flat at `z`s 0 and -50.
fn overlay(ground: &[Trapezoid], upper: &[Trapezoid]) -> PathingOverlay {
    let (g, _) = plane_mesh(0, None, ground, HeightSource::Terrain, &|_, _| 0.0);
    let (u, _) = plane_mesh(1, None, upper, HeightSource::Flat(-50.0), &|_, _| -50.0);
    assemble(1, vec![g, u])
}

fn radius(p: [f32; 2]) -> f32 {
    (p[0] - 0.5).hypot(p[1] - 0.5)
}

/// Catches a triangle drawn past the rim (no clip, or a clip at the wrong
/// radius or a rotated 16-gon), the shadow left uncut, an outline crossing the
/// rim.
#[test]
fn no_vertex_is_outside_the_disc_after_the_clip() {
    // One huge square over the whole disc, and an upper plane crossing it.
    let ground = [square(-20_000.0, 20_000.0, -20_000.0, 20_000.0)];
    let upper = [square(-300.0, 9000.0, -200.0, 200.0)];
    let o = overlay(&ground, &upper);
    let turned = CompassBasis { x: 0.6, y: 0.8 };
    for basis in [CompassBasis::LOCKED, turned] {
        let got = on_compass(&o, ORIGIN, basis, DrawStyle::default());
        assert!(!got.fill.is_empty() && !got.shadow.is_empty() && !got.outline.is_empty());
        assert_eq!(got.fill.len() % 3, 0);
        let worst = got
            .fill
            .iter()
            .chain(&got.shadow)
            .chain(got.outline.iter().flatten())
            .map(|&p| radius(p))
            .fold(0.0_f32, f32::max);
        assert!(worst <= COMPASS_RIM + 1e-5, "{worst} past the rim");
        assert!(
            worst >= COMPASS_RIM * 0.98,
            "the clip reaches the rim: {worst}"
        );
    }
}

/// Catches a small trapezoid near the origin cut or dropped, a far one drawn,
/// the shadow not dropped, the ground's border outlined, the upper plane under
/// the ground.
#[test]
fn inside_kept_whole_far_dropped_ground_first() {
    let ground = [
        square(-100.0, 100.0, -100.0, 100.0),
        square(30_000.0, 30_100.0, 0.0, 100.0),
    ];
    let upper = [square(200.0, 300.0, 0.0, 100.0)];
    let o = overlay(&ground, &upper);
    let got: PathingDraw = on_compass(&o, ORIGIN, CompassBasis::LOCKED, DrawStyle::default());
    assert_eq!(got.fill.len(), 12, "two squares inside, two triangles each");
    assert_eq!(got.shadow.len(), 12);
    assert!((got.shadow[0][1] - (got.fill[0][1] - SHADOW_DROP)).abs() < 1e-6);
    // Locked north-up: game (-100, 100) is up-left of the centre.
    let first = got.fill[0];
    assert!(first[0] < 0.5 && first[1] > 0.5, "{first:?}");
    // The upper square's corners are right of the centre and come last.
    assert!(got.fill[6..].iter().all(|p| p[0] > 0.5));
    assert_eq!(got.outline.len(), 4, "only the upper plane is outlined");
    assert_eq!(PathingMode::from_pref(0), PathingMode::Off);
    assert_eq!(PathingMode::from_pref(1), PathingMode::Over);
    assert_eq!(PathingMode::from_pref(2), PathingMode::Replace);
    assert_eq!(PathingMode::from_pref(9), PathingMode::Off);
}
