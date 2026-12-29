#![allow(clippy::float_cmp, reason = "exact transcribed values")]

use super::*;

fn marker(shape: Shape, border: f32) -> Marker {
    Marker {
        shape,
        color: 0xFF80_8080,
        border_color: 0xFFFF_0000,
        border_thickness: border,
        size: 100.0,
        circle: CircleStyle {
            filled: true,
            line_thickness: 5.0,
        },
        brightness: 0.0,
    }
}

/// The tear is 24 vertices pointing along the facing, 1.8 × size out; its
/// rim is the modifier darker and its centre lighter. The border draws
/// first, in the border colour, `border` larger. Fails when the facing is
/// ignored (the tip on `+x` for a `+y` facing).
#[test]
fn a_tear_points_along_the_facing_with_its_border_under_it() {
    let mut t = Triangles::default();
    super::marker(
        &mut t,
        [1000.0, 2000.0],
        [0.0, 1.0],
        &marker(Shape::Tear, 20.0),
    );
    assert_eq!(t.positions.len(), 48, "the border's tear, then the tear");
    // The border's tip: 1.8 × 120 up the facing.
    let tip = t.positions[0];
    assert!((tip[0] - 1000.0).abs() < 1e-3 && (tip[1] - 2216.0).abs() < 1e-3);
    assert_eq!(t.colours[0], 0xFFFF_0000, "the border has no modifier");
    assert_eq!(
        t.colours[24], 0xFF62_6262,
        "the rim: colour less the modifier"
    );
    assert_eq!(
        t.colours[26], 0xFF9E_9E9E,
        "the centre: colour plus the modifier"
    );
}

/// A filled circle is a fan of `clamp(r / 2, 8, 64)` triangles; a ring
/// two triangles a segment. Alpha 0 draws nothing.
#[test]
fn circles_fans_rings_and_invisible_markers() {
    assert_eq!(segments(4.0), 8);
    assert_eq!(segments(100.0), 50);
    assert_eq!(segments(1000.0), 64);
    let mut t = Triangles::default();
    super::marker(&mut t, [0.0, 0.0], [1.0, 0.0], &marker(Shape::Circle, 0.0));
    assert_eq!(t.positions.len(), 50 * 3);
    let mut ring = marker(Shape::Circle, 0.0);
    ring.circle.filled = false;
    let mut t = Triangles::default();
    super::marker(&mut t, [0.0, 0.0], [1.0, 0.0], &ring);
    assert_eq!(t.positions.len(), 50 * 6);
    let inner = t.positions[2];
    assert!((inner[0].hypot(inner[1]) - 95.0).abs() < 1e-3, "5 wide");
    let mut clear = marker(Shape::Star, 10.0);
    clear.color &= 0x00FF_FFFF;
    let mut t = Triangles::default();
    super::marker(&mut t, [0.0, 0.0], [1.0, 0.0], &clear);
    assert!(t.positions.is_empty(), "{:?}", t.positions);
}

/// The layers draw last first: layer 0 on top. Only the active ones.
#[test]
fn layer_zero_draws_last() {
    let mut a = Appearance {
        active_layers: 0b101,
        ..Appearance::default()
    };
    a.layers[0] = marker(Shape::Quad, 0.0);
    a.layers[1] = marker(Shape::Star, 0.0);
    a.layers[2] = marker(Shape::Circle, 0.0);
    let mut t = Triangles::default();
    appearance(&mut t, [0.0, 0.0], [1.0, 0.0], &a);
    assert_eq!(
        t.positions.len(),
        50 * 3 + 12,
        "the circle, then the quad; no star"
    );
}
