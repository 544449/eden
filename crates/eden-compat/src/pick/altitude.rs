//! The map altitude query's composition: the map-rect clamp, the terrain leg, and
//! the prop ("bridge") leg for a point on a prop plane.
//!
//! | here | client |
//! |---|---|
//! | [`map_altitude_at`] | the map altitude query |
//! | [`clamp_to_rect`] | its first step |
//! | [`intersect_floor`] | the model collision floor intersect |
//! | (the lookup the caller passes) | the path's prop lookup → the props' altitude intersect |
//!
//! ```text
//! map_altitude_at(x, y, plane, radius)
//!   outside the map rect (NaN is outside)  -> clamp x, y inside by min(1, extent)
//!   alt = undecimated terrain altitude(x, y, radius), 0 on a miss
//!   plane != 0:
//!     (prop, layer) = the plane-to-prop lookup with (plane)       the caller's `prop_of`
//!     (prop, layer) = the path's prop(plane)   the caller's `prop_of`
//!     ray down from 12000 above {x, y, alt}    the collision floor intersect
//!     hit -> alt = client_min(alt, propAlt)    up is -Z: the higher surface
//! ```
//!
//! # What is not here
//!
//! - **The path-engine short-circuit**: it tests the `PathEngine` SDK's
//!   mesh, which only a loaded
//!   `PathEngine.dll` sets, and no retail install ships one. Dead on retail; left out.
//! - **The normal** (`(0, 0, −1)` on the prop path) and the return flag: the
//!   marker's caller reads neither.
//! - **An out-of-range plane** is the client's fatal assertion; the
//!   caller's `prop_of` answers `None` and the terrain stands.
//!
//! # Precision
//!
//! `f32` per operation.

use super::geoset::{Geoset, Scratch, geoset_intersect_cylinder};
use super::map::GROUND_PLANE;
use super::{Vec3, client_max, client_min};
use crate::Mat3x4;
use crate::intersect::{HeightGrid, query_altitude};

/// The floor intersect's lift: the floor ray starts this far
/// above the query point (`12000.0`; the game's up is −Z).
pub const FLOOR_LIFT: f32 = 12_000.0;

/// The floor ray's direction, straight down: `(0, 0, 1)`.
pub const FLOOR_DOWN: Vec3 = [0.0, 0.0, 1.0];

/// The clamp's inset cap: a clamped point lies `min(1.0, extent)` inside the
/// rect.
pub const RECT_INSET: f32 = 1.0;

/// One prop as the floor query reads it: its world matrix and its model's
/// collision geosets, in file order.
#[derive(Clone, Copy, Debug)]
pub struct PropFloor<'a> {
    /// The model instance's world transform ([`super::geoset::prop_world`]).
    pub world: Mat3x4,
    /// The model's collision geosets.
    pub geosets: &'a [Geoset<'a>],
}

/// The map altitude query's clamp: a point outside `rect` (`{x0, y0, x1, y1}`,
/// closed; a NaN coordinate counts as outside) is moved `min(1, extent)`
/// inside it per axis; a point inside is returned as it is.
///
/// The order is the client's: both insets, then `x` up and down, then `y`.
#[must_use]
pub fn clamp_to_rect(rect: [f32; 4], x: f32, y: f32) -> [f32; 2] {
    let [min_x, min_y, max_x, max_y] = rect;
    let inside = min_x <= x && min_y <= y && x <= max_x && y <= max_y;
    if inside {
        return [x, y];
    }
    let ex = client_min(RECT_INSET, max_x - min_x);
    let ey = client_min(RECT_INSET, max_y - min_y);
    let x = client_min(client_max(x, min_x + ex), max_x - ex);
    let y = client_min(client_max(y, min_y + ey), max_y - ey);
    [x, y]
}

/// The client's collision floor intersect for the 0-based `layer` the path's
/// prop lookup stores: one collision geoset, a ray straight down from
/// [`FLOOR_LIFT`] above `p` through [`geoset_intersect_cylinder`], `t` from
/// `+inf`. The topmost surface's height, or `None` (no such geoset, or a miss).
pub fn intersect_floor(
    prop: PropFloor<'_>,
    p: Vec3,
    layer: u32,
    radius: f32,
    scratch: &mut Scratch,
) -> Option<f32> {
    let geoset = *prop.geosets.get(usize::try_from(layer).ok()?)?;
    let o = [p[0], p[1], p[2] - FLOOR_LIFT];
    let mut t = f32::INFINITY;
    let hit =
        geoset_intersect_cylinder(geoset, &prop.world, o, FLOOR_DOWN, radius, &mut t, scratch);
    hit.then(|| (p[2] - FLOOR_LIFT) + t)
}

/// The map altitude query's altitude (module docs): `rect` is the map rect, `terrain`
/// the heightfield (none: the terrain leg misses), `prop_of(plane)` the path's prop
/// lookup and the prop it names (`None` for a plane with no prop).
#[must_use]
pub fn map_altitude_at<'a>(
    rect: [f32; 4],
    terrain: Option<&HeightGrid<'_>>,
    point: (f32, f32, u32),
    radius: f32,
    prop_of: impl Fn(u32) -> Option<(PropFloor<'a>, u32)>,
    scratch: &mut Scratch,
) -> f32 {
    let (x, y, plane) = point;
    let [x, y] = clamp_to_rect(rect, x, y);
    // A miss reads 0.
    let alt = terrain
        .and_then(|grid| query_altitude(grid, [x, y], radius, false))
        .map_or(0.0, |sample| sample.altitude);
    if plane == GROUND_PLANE {
        return alt;
    }
    let Some((prop, layer)) = prop_of(plane) else {
        return alt;
    };
    match intersect_floor(prop, [x, y, alt], layer, radius, scratch) {
        Some(prop_alt) => client_min(alt, prop_alt),
        None => alt,
    }
}
