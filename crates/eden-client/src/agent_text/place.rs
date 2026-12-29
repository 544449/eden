//! Where a name tag goes and how faded it is: the in-range bit, the anchor's
//! projection and the distance fade, rounded as the client's.
//!
//! | here | the client | status |
//! |---|---|---|
//! | [`in_range`] | the range test | each difference stored `f32`; `d² = (dx² + dy²) + dz²` stored `f32`; in range only when `d² < 2250000.0` (NaN: out) |
//! | [`project`] | the tag's anchor | `z' = f32(z + 2.0)`; `inv = f32(1/w)` when `w > 0` (`w ≤ 0` or NaN hides), `ndc = f32(x·inv)`, `f32(y·inv)`; on screen unless `x < −1`, `x > 1`, `y < −1` or `y > 1` (a NaN `ndc` is on screen) |
//! | [`fade_opacity`] | the fade | `d² = (dx² + dy²) + dz²` of `eye − agent_position`, stored `f32`; `v = f32((d² − 1e6)/8e6)`; `v = v < 1 ? v : 1` (**NaN → 1**); `v = v < 0 ? 0 : v`; `f32(f32(1 − v)·0.45f) + 0.55f` |
//!
//! **The projection is Eden's camera** (the pick's, `crate::pick::PickCamera`,
//! so a tag sits where the picture and the pick put the agent): view space
//! `(vx, vy, vz)`, `clip = (vx·far/w, vy·far/h, ·, vz)` for the frustum's
//! half-extents `w`, `h` at `far`. The client's divide follows.

use crate::pick::PickCamera;

/// The range: `d² < 1500²`.
pub const IN_RANGE_SQ: f32 = 2_250_000.0;

/// The tag's anchor: this far below the feet (the game's `z` grows down).
pub const NAME_TAG_DROP: f32 = 2.0;

/// The fade starts at `d² = 1e6` ...
pub const FADE_NEAR_SQ: f32 = 1_000_000.0;
/// ...and is full `8e6` later.
pub const FADE_SPAN_SQ: f32 = 8_000_000.0;
/// The faded share of the opacity, `0.45`.
pub const FADE_SHARE: f32 = 0.45;
/// The opacity a fully faded tag keeps, `0.55`.
pub const FADE_FLOOR: f32 = 0.55;

/// `|a − b|²` as both routines compute it: each difference an `f32`, then
/// `(dx² + dy²) + dz²`, every operation rounded to `f32` (the grouping moves
/// the last bit).
#[must_use]
pub fn dist_sq(a: [f32; 3], b: [f32; 3]) -> f32 {
    let [dx, dy, dz] = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (dx * dx + dy * dy) + dz * dz
}

/// The name flag `0x20`: `position` within 1500 of the viewpoint (NaN: not).
#[must_use]
pub fn in_range(position: [f32; 3], viewpoint: [f32; 3]) -> bool {
    dist_sq(position, viewpoint) < IN_RANGE_SQ
}

/// A tag's opacity seen from `eye` for an agent at `position`; `1.0` when
/// pref `0x3c` (`no_fade`) is set.
#[must_use]
pub fn fade_opacity(eye: [f32; 3], position: [f32; 3], no_fade: bool) -> f32 {
    if no_fade {
        return 1.0;
    }
    let v = (dist_sq(eye, position) - FADE_NEAR_SQ) / FADE_SPAN_SQ;
    let v = if v < 1.0 { v } else { 1.0 };
    let v = if v < 0.0 { 0.0 } else { v };
    (1.0 - v) * FADE_SHARE + FADE_FLOOR
}

/// The tag's anchor for an agent at `position`: [`NAME_TAG_DROP`] below it.
#[must_use]
pub fn anchor(position: [f32; 3]) -> [f32; 3] {
    [position[0], position[1], position[2] + NAME_TAG_DROP]
}

/// The frame rect for the tag: the anchor's normalised device
/// coordinates (`+y` up) through `camera`, or `None` when the tag hides
/// (behind the eye, off screen, or a degenerate camera).
#[must_use]
pub fn project(camera: &PickCamera, position: [f32; 3]) -> Option<[f32; 2]> {
    project_point(camera, anchor(position))
}

/// [`project`] for an anchor `p` already placed (the floaters' arms,
/// `crate::floaters`).
#[must_use]
pub fn project_point(camera: &PickCamera, p: [f32; 3]) -> Option<[f32; 2]> {
    let frustum = camera.frustum()?;
    let view = camera.view()?;
    let row = |r: [f32; 4]| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3];
    let [r0, r1, r2] = view.rows;
    let (vx, vy, w) = (row(r0), row(r1), row(r2));
    let [[half_w, ..], [_, half_h, ..], [_, _, far, _]] = frustum;
    let (x, y) = (vx * (far / half_w), vy * (far / half_h));
    // `w <= 0`, or NaN, hides.
    if w.is_nan() || w <= 0.0 {
        return None;
    }
    let inv = 1.0 / w;
    let ndc = [x * inv, y * inv];
    let off = ndc[0] < -1.0 || ndc[0] > 1.0 || ndc[1] < -1.0 || ndc[1] > 1.0;
    (!off).then_some(ndc)
}
