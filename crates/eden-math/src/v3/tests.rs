#![allow(clippy::float_cmp, reason = "exact results of small whole numbers")]

use super::{add, cross, dot, length, normalize, scale, sub};

/// The component operations on whole numbers (exact in `f32`).
#[test]
fn the_component_operations() {
    let a = [1.0, 2.0, 3.0];
    let b = [4.0, -5.0, 6.0];
    assert_eq!(sub(a, b), [-3.0, 7.0, -3.0]);
    assert_eq!(add(a, b), [5.0, -3.0, 9.0]);
    assert_eq!(scale(a, -2.0), [-2.0, -4.0, -6.0]);
    assert_eq!(dot(a, b), 12.0);
}

/// The cross product is right-handed (`x × y = z`) and perpendicular to
/// both factors.
#[test]
fn the_cross_product_is_right_handed() {
    assert_eq!(cross([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]), [0.0, 0.0, 1.0]);
    let a = [1.0, 2.0, 3.0];
    let b = [4.0, -5.0, 6.0];
    let c = cross(a, b);
    assert_eq!(c, [27.0, 6.0, -13.0]);
    assert_eq!([dot(a, c), dot(b, c)], [0.0, 0.0]);
}

/// The length and the unit vector; the zero vector stays zero.
#[test]
fn length_and_normalize() {
    assert_eq!(length([3.0, 4.0, 12.0]), 13.0);
    assert_eq!(normalize([0.0, 3.0, 4.0]), [0.0, 0.6, 0.8]);
    assert_eq!(normalize([0.0; 3]), [0.0; 3]);
}

/// The dot product sums left to right with no fused multiply-add: the
/// result is the plain expression's, bit for bit, on values where a fused
/// form would round differently.
#[test]
fn the_dot_product_is_the_plain_expression() {
    let a = [0.1_f32, 0.7, 1.0e-3];
    let b = [0.3_f32, 0.9, 7.0];
    let plain = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    assert_eq!(dot(a, b).to_bits(), plain.to_bits());
}
