//! The client's screen-to-world pick: the ray a click casts, and the three
//! things it is tested against.
//!
//! Operand orders are the client's.
//!
//! | here | client |
//! |---|---|
//! | [`frustum_point`] | the frustum point and the matrix's inverse transform |
//! | [`normalize_table`] | the direction normalise |
//! | [`pick_ray`] | the ray the walk-on-click and the agent finder both build |
//! | [`geoset`] | the walkable-prop mesh test |
//! | [`terrain`] | the terrain intersection query |
//! | [`agent`] | the agent cylinder |
//! | [`cone`] | the agent model fallback, the model cone test |
//! | [`map`] | the map intersection query: props, then terrain |
//! | [`altitude`] | the map altitude query: the clamp, the terrain, the bridge |
//! | [`ndc_from_pixel`] | the pixel → NDC chain |
//!
//! The order's map-rect gate is
//! `eden_client::world::World::order_move`'s, the one copy.
//!
//! # Precision
//!
//! **Every operation rounds to `f32`**: the code below is plain `f32` arithmetic in
//! the client's association, and never `mul_add`.
//!
//! # Coordinates
//!
//! In the game's world, **up is `-Z`**. The pick input is normalised device
//! coordinates with **`+y` up** (the pixel row is flipped).

// Client arithmetic kept statement for statement: the float compares
// are the client's own exact tests, and the argument lists mirror its
// signatures. Silenced once here with the reason, as `intersect.rs` does.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::float_cmp,
    clippy::many_single_char_names,
    clippy::similar_names
)]

use crate::Mat3x4;
use crate::table_math::table_inv_sqrt;

pub mod agent;
pub mod altitude;
pub mod cone;
pub mod geoset;
pub mod map;
pub mod terrain;

/// A point or direction in the client's world or line space.
pub type Vec3 = [f32; 3];

/// A client matrix's flags word: bit `0x2`, the matrix carries a scale.
pub const GR_MATRIX_SCALE: u32 = 0x2;

/// A client matrix's flags word: bit `0x4`, the scale is not uniform. The
/// inverse transform asserts it clear.
pub const GR_MATRIX_NON_UNIFORM_SCALE: u32 = 0x4;

/// The frustum point's near depth: `2^-10`.
pub const FRUSTUM_NEAR_W: f32 = 0.000_976_562_5;

/// A client matrix: three rows of four (translation in each row's `.w`) and
/// the flags word.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix {
    /// The rows, row-major.
    pub rows: Mat3x4,
    /// The flags: [`GR_MATRIX_SCALE`], [`GR_MATRIX_NON_UNIFORM_SCALE`], ...
    pub flags: u32,
}

/// The client matrix's inverse transform: the point in the
/// frame `view` maps world points into, taken back to world.
///
/// `None` where the client asserts: a scaled matrix whose scale is not
/// uniform.
#[must_use]
pub fn inverse_transform_point(view: &Matrix, p: Vec3) -> Option<Vec3> {
    let v = &view.rows;
    let d0 = p[0] - v[0][3];
    let d1 = p[1] - v[1][3];
    let d2 = p[2] - v[2][3];
    let mut ox = (d0 * v[0][0] + d1 * v[1][0]) + d2 * v[2][0];
    let mut oy = (d0 * v[0][1] + d1 * v[1][1]) + d2 * v[2][1];
    let mut oz = (d0 * v[0][2] + d1 * v[1][2]) + d2 * v[2][2];
    if view.flags & GR_MATRIX_SCALE != 0 {
        if view.flags & GR_MATRIX_NON_UNIFORM_SCALE != 0 {
            return None;
        }
        // 1 / |column 0|^2.
        let s = 1.0 / ((v[0][0] * v[0][0] + v[1][0] * v[1][0]) + v[2][0] * v[2][0]);
        ox *= s;
        oy *= s;
        oz *= s;
    }
    Some([ox, oy, oz])
}

/// The client's frustum point `(x, y, mode)`: the world
/// point at NDC `(x, y)` on the plane `frustum` puts at depth `w`, where
/// `w = 2^-10` for `mode == 0` (`near == true`) and `1` otherwise.
///
/// `frustum` is the top of the frustum-inverse stack (it maps
/// `(x·w, y·w, w, 1)` to view space) and `view` the top of the view stack.
/// **The client groups each row as `((F0·X + F1·Y) + F2·w) + F3`**,
/// the translation last.
///
/// `None` as [`inverse_transform_point`].
#[must_use]
pub fn frustum_point(frustum: &Mat3x4, view: &Matrix, x: f32, y: f32, near: bool) -> Option<Vec3> {
    let w = if near { FRUSTUM_NEAR_W } else { 1.0 };
    let y_w = y * w;
    let x_w = x * w;
    let row = |r: &[f32; 4]| ((r[0] * x_w + r[1] * y_w) + r[2] * w) + r[3];
    inverse_transform_point(view, [row(&frustum[0]), row(&frustum[1]), row(&frustum[2])])
}

/// The direction normalise both pick rays use: `(x² + y²) + z²`, the **table**
/// inverse square root, then `(x·inv, y·inv, inv·z)`.
#[must_use]
pub fn normalize_table(v: Vec3) -> Vec3 {
    let len_sq = (v[0] * v[0] + v[1] * v[1]) + v[2] * v[2];
    let inv = table_inv_sqrt(len_sq);
    [v[0] * inv, v[1] * inv, inv * v[2]]
}

/// A pick ray: from the frustum's near point, along a table-normalised
/// direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PickRay {
    /// the frustum point with `(x, y, 0)` — **not** the camera eye.
    pub origin: Vec3,
    /// `normalize_table(far - near)`.
    pub dir: Vec3,
}

/// The ray a click at NDC `ndc` casts: the two frustum points, subtracted
/// (each component its own `f32` subtraction), then [`normalize_table`].
///
/// **Not** the client's frustum vector, which the client does not use here
/// and which differs in the low bits.
///
/// `None` as [`inverse_transform_point`].
#[must_use]
pub fn pick_ray(frustum: &Mat3x4, view: &Matrix, ndc: [f32; 2]) -> Option<PickRay> {
    let near = frustum_point(frustum, view, ndc[0], ndc[1], true)?;
    let far = frustum_point(frustum, view, ndc[0], ndc[1], false)?;
    let delta = [far[0] - near[0], far[1] - near[1], far[2] - near[2]];
    Some(PickRay {
        origin: near,
        dir: normalize_table(delta),
    })
}

/// A window pixel to the game view's NDC, the client's three steps:
/// the window-normalised, `y`-flipped pair, the scale to UI units, and the
/// rect's client-to-3D conversion:
///
/// ```text
/// u = px / W                  v = 1 - (py + 1) / H      (0 when W or H is 0)
/// c = (ui.x·u - r.x0, v·ui.y - r.y0)
/// ndc = (c / (r.x1 - r.x0)) · 2 - 1        (as f + f - 1)
/// ```
///
/// `ui` is the UI screen size and `frame` the game view's rect in it
/// (`{x0, y0, x1, y1}`); a view covering a window at UI scale 1 is
/// `ui = (W, H)`, `frame = (0, 0, W, H)`. Assumed: no input translation is
/// installed in normal play.
#[must_use]
pub fn ndc_from_pixel(
    pixel: [u32; 2],
    window: [u32; 2],
    ui: [f32; 2],
    frame: [f32; 4],
) -> [f32; 2] {
    #[allow(
        clippy::cast_precision_loss,
        reason = "the client's own u32 -> f32 rounding"
    )]
    let (px, py1, w, h) = (
        pixel[0] as f32,
        pixel[1].wrapping_add(1) as f32,
        window[0] as f32,
        window[1] as f32,
    );
    let u = if window[0] == 0 { 0.0 } else { px / w };
    let v = if window[1] == 0 { 0.0 } else { 1.0 - py1 / h };
    let cx = ui[0] * u - frame[0];
    let cy = v * ui[1] - frame[1];
    let fx = cx / (frame[2] - frame[0]);
    let fy = cy / (frame[3] - frame[1]);
    [(fx + fx) - 1.0, (fy + fy) - 1.0]
}

/// The client's `min(&p, &q)`: `q > p ? p : q` — the second argument on a tie or
/// when either is NaN.
#[must_use]
pub(crate) fn client_min(p: f32, q: f32) -> f32 {
    if q > p { p } else { q }
}

/// The client's `max(&p, &q)`: `q < p ? p : q` — the second argument on a tie or
/// when either is NaN.
#[must_use]
pub(crate) fn client_max(p: f32, q: f32) -> f32 {
    if q < p { p } else { q }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_ground;
