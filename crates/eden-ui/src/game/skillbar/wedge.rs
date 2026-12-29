//! The recharge clock wedge: the **remaining** part of the turn, from `θ =
//! 2π·elapsed/total` to `2π`, as a triangle fan from the centre to the rect's edges. `θ
//! = 0` is the middle of the top edge and the wedge shrinks clockwise. Solid colour
//! `0xA0000000`.
//!
//! The client walks its octant table `{π/4, 3π/4, 5π/4, 7π/4, 2π}` — the
//! corners of a square; Eden puts each fan point on the rect by the same
//! angle, so a square icon gets the client's corners exactly.

use std::f32::consts::{FRAC_PI_4, TAU};

use egui::epaint::{Color32, Mesh, Vertex};

use super::super::{DeviceRect, WHITE};

/// The wedge's colour, RGBA.
pub const WEDGE_COLOUR: [u8; 4] = [0, 0, 0, 0xA0];

/// The fan's corner angles after the start: a square's corners clockwise from the
/// top middle, then a full turn to close the fan.
const OCTANTS: [f32; 5] = [
    FRAC_PI_4,
    3.0 * FRAC_PI_4,
    5.0 * FRAC_PI_4,
    7.0 * FRAC_PI_4,
    TAU,
];

/// The point on `r`'s boundary at clock angle `theta` (0 = up, clockwise,
/// y down).
fn edge_point(r: DeviceRect, theta: f32) -> [f32; 2] {
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let (dx, dy) = (theta.sin(), -theta.cos());
    let tx = if dx.abs() > f32::EPSILON {
        (r.w / 2.0) / dx.abs()
    } else {
        f32::INFINITY
    };
    let ty = if dy.abs() > f32::EPSILON {
        (r.h / 2.0) / dy.abs()
    } else {
        f32::INFINITY
    };
    let t = tx.min(ty);
    [cx + dx * t, cy + dy * t]
}

/// The wedge mesh over `r` (device pixels) for `fraction` of the turn
/// elapsed; empty when nothing remains.
#[must_use]
pub fn wedge(r: DeviceRect, fraction: f32) -> Mesh {
    let mut mesh = Mesh::with_texture(WHITE.texture_id());
    let fraction = if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let start = TAU * fraction;
    if start >= TAU {
        return mesh;
    }
    let [cr, cg, cb, ca] = WEDGE_COLOUR;
    let colour = Color32::from_rgba_premultiplied(cr, cg, cb, ca);
    let vertex = |p: [f32; 2]| Vertex {
        pos: egui::pos2(p[0], p[1]),
        uv: egui::pos2(0.5, 0.5),
        color: colour,
    };
    mesh.vertices
        .push(vertex([r.x + r.w / 2.0, r.y + r.h / 2.0]));
    mesh.vertices.push(vertex(edge_point(r, start)));
    for &angle in OCTANTS.iter().filter(|&&a| a > start) {
        mesh.vertices.push(vertex(edge_point(r, angle)));
    }
    let n = u32::try_from(mesh.vertices.len()).unwrap_or(0);
    for i in 1..n.saturating_sub(1) {
        mesh.indices.extend([0, i, i.saturating_add(1)]);
    }
    mesh
}
