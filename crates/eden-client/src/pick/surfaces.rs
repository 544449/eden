//! The map's surfaces around a point as triangles, for the traced sound
//! (`eden_audio::acoustics`): the ground's cells and the `Sight` chunk's
//! convex hulls, the solids the client's own sound test asks. **OURS**: the
//! client casts single segments and never builds these.
//!
//! A hull is stored as planes. Each face is a large square on its plane, cut
//! by every other plane of the hull; the pieces are placed through the
//! inverse of the instance's world-to-local matrix.

use eden_assets::map::{Hull, HullPlane, SightChunk, SightInstance};
use eden_compat::intersect::{CELL_SIZE, HeightGrid};
use eden_math::v3::{add, cross, dot, length, scale, sub};

use super::MapPick;

/// One triangle.
pub type Triangle = [[f32; 3]; 3];

/// The surfaces near a point, in world units.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surfaces {
    /// The terrain's, each with its cell's land type (0 where unset).
    pub ground: Vec<(Triangle, u8)>,
    /// The hulls'.
    pub solid: Vec<Triangle>,
}

/// Half the side of the square a face is cut from, hull units: past any
/// model's extent.
const FACE_REACH: f32 = 65_536.0;
/// Hulls with more planes than this are left out (retail's most is 125).
const MAX_PLANES: usize = 256;
/// A determinant smaller than this has no usable inverse.
const FLAT: f32 = 1e-12;

impl MapPick {
    /// The surfaces within `radius` of `centre`, with the instances' states
    /// (`crate::walk::camera::sight::state::SightState::states`). A hull that
    /// holds `centre` is left out: a listener inside it would hear nothing. So
    /// is the ground above one ([`Self::under_ground`]).
    #[must_use]
    pub fn surfaces_near(&self, centre: [f32; 3], radius: f32, state: &[u32]) -> Surfaces {
        Surfaces {
            ground: self
                .terrain
                .as_ref()
                .filter(|_| !self.under_ground(centre))
                .and_then(|t| Some((t.grid()?, t.land.as_slice())))
                .map_or_default(|(grid, land)| ground_near(&grid, land, centre, radius)),
            solid: self
                .sight
                .as_ref()
                .map_or_default(|chunk| hulls_near(chunk, state, centre, radius)),
        }
    }
}

impl MapPick {
    /// Whether the terrain passes above `at`: a tunnel or a cave mouth built
    /// of props through a hill.
    #[must_use]
    pub fn under_ground(&self, [x, y, z]: [f32; 3]) -> bool {
        let point = eden_pathing::MapPoint { x, y, plane: 0 };
        self.altitude_known(point, 0.0).is_some_and(|top| top < z)
    }
}

/// The cells within `radius` of `centre`, two triangles each.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "a cell index clamped to the grid, at most 32,768"
)]
fn ground_near(
    grid: &HeightGrid<'_>,
    land: &[u8],
    centre: [f32; 3],
    radius: f32,
) -> Vec<(Triangle, u8)> {
    let land_at = |column: u32, row: u32| {
        let cell = row
            .checked_mul(grid.columns().checked_sub(1)?)?
            .checked_add(column)?;
        land.get(usize::try_from(cell).ok()?).copied()
    };
    let [min_x, _, _, max_y] = grid.rect();
    let cells = |low: f32, count: u32| {
        let last = count.saturating_sub(1);
        let at = |v: f32| (v / CELL_SIZE).floor().clamp(0.0, last as f32) as u32;
        at(low - radius)..at(low + radius + CELL_SIZE)
    };
    let corner = |column: u32, row: u32| {
        Some([
            min_x + column as f32 * CELL_SIZE,
            max_y - row as f32 * CELL_SIZE,
            grid.height_at(column, row),
        ])
        .filter(|p| p[2].is_finite())
    };
    let mut out = Vec::new();
    for row in cells(max_y - centre[1], grid.rows()) {
        for column in cells(centre[0] - min_x, grid.columns()) {
            let (right, below) = (column.saturating_add(1), row.saturating_add(1));
            if let (Some(a), Some(b), Some(c), Some(d)) = (
                corner(column, row),
                corner(right, row),
                corner(column, below),
                corner(right, below),
            ) {
                let kind = land_at(column, row).unwrap_or(0);
                out.push(([a, b, c], kind));
                out.push(([b, d, c], kind));
            }
        }
    }
    out
}

/// The live hulls' faces within `radius` of `centre`.
fn hulls_near(chunk: &SightChunk, state: &[u32], centre: [f32; 3], radius: f32) -> Vec<Triangle> {
    let mut out = Vec::new();
    // Lists are shared per model: each hull's faces are cut once.
    let mut faces: std::collections::HashMap<u32, Vec<Triangle>> = std::collections::HashMap::new();
    for (index, instance) in chunk.instances.iter().enumerate() {
        let Some(place) = Placement::of(instance) else {
            continue;
        };
        let st = state.get(index).copied().unwrap_or(0);
        let Some(list) = usize::try_from(instance.list)
            .ok()
            .and_then(|i| chunk.hull_lists.get(i))
        else {
            continue;
        };
        let local = place.to_local(centre);
        for &id in chunk.hulls_of(list) {
            let Some(hull) = usize::try_from(id).ok().and_then(|i| chunk.hulls.get(i)) else {
                continue;
            };
            if !live(hull, st) {
                continue;
            }
            let planes = chunk.planes_of(hull);
            // How far outside the hull the centre is, at least: the largest
            // plane distance, scaled to the world.
            let outside = planes
                .iter()
                .map(|p| side(p, local) / length(p.normal).max(f32::MIN_POSITIVE))
                .fold(f32::NEG_INFINITY, f32::max);
            // A NaN is skipped with the far ones.
            if !(outside > 0.0 && outside * place.least_scale <= radius) {
                continue;
            }
            let cut = faces.entry(id).or_insert_with(|| faces_of(planes));
            out.extend(cut.iter().map(|t| t.map(|p| place.to_world(p))));
        }
    }
    out.retain(|t| t.iter().flatten().all(|v| v.is_finite()));
    out
}

/// Whether the sound's sight test would ask this hull (either class, its
/// state gate open).
const fn live(hull: &Hull, state: u32) -> bool {
    let f = hull.flags;
    f & (Hull::FLAG_CLASS_A | Hull::FLAG_CLASS_B) != 0
        && (f & Hull::FLAG_STATE_1 == 0 || state == 1)
        && (f & Hull::FLAG_STATE_2 == 0 || state == 2)
}

/// An instance's two transforms.
struct Placement {
    /// World to local: the 3 x 3's rows.
    rows: [[f32; 3]; 3],
    /// What is added after them.
    offset: [f32; 3],
    /// The inverse of the rows, row-major.
    inverse: [[f32; 3]; 3],
    /// World units per local unit along the most shrunk axis.
    least_scale: f32,
}

impl Placement {
    /// `None` for a matrix that is not finite or not invertible.
    fn of(instance: &SightInstance) -> Option<Self> {
        let m = instance.world_to_local;
        if m.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let rows = [[m[0], m[1], m[2]], [m[4], m[5], m[6]], [m[8], m[9], m[10]]];
        let [r0, r1, r2] = rows;
        let det = dot(r0, cross(r1, r2));
        if det.abs() < FLAT {
            return None;
        }
        // The inverse's columns.
        let (x, y, z) = (cross(r1, r2), cross(r2, r0), cross(r0, r1));
        let longest = length(r0).max(length(r1)).max(length(r2));
        Some(Self {
            rows,
            offset: [m[3], m[7], m[11]],
            inverse: [
                [x[0] / det, y[0] / det, z[0] / det],
                [x[1] / det, y[1] / det, z[1] / det],
                [x[2] / det, y[2] / det, z[2] / det],
            ],
            least_scale: 1.0 / longest,
        })
    }

    fn to_local(&self, p: [f32; 3]) -> [f32; 3] {
        add(self.rows.map(|row| dot(row, p)), self.offset)
    }

    fn to_world(&self, p: [f32; 3]) -> [f32; 3] {
        let q = sub(p, self.offset);
        self.inverse.map(|row| dot(row, q))
    }
}

/// The hull's faces as triangles, in its own space.
fn faces_of(planes: &[HullPlane]) -> Vec<Triangle> {
    let mut out = Vec::new();
    if planes.len() > MAX_PLANES {
        return out;
    }
    for (i, plane) in planes.iter().enumerate() {
        let mut face = square_on(plane);
        for (j, other) in planes.iter().enumerate() {
            if i != j {
                face = cut(&face, other);
            }
        }
        if let Some((&first, rest)) = face.split_first() {
            out.extend(rest.windows(2).filter_map(|w| match w {
                &[b, c] => Some([first, b, c]),
                _ => None,
            }));
        }
    }
    out
}

/// A square of [`FACE_REACH`] on `plane`; empty for a plane with no normal.
fn square_on(plane: &HullPlane) -> Vec<[f32; 3]> {
    let len = length(plane.normal);
    if !(len.is_finite() && len > 0.0 && plane.distance.is_finite()) {
        return Vec::new();
    }
    let n = scale(plane.normal, 1.0 / len);
    let foot = scale(n, -plane.distance / len);
    // The axis least along the normal gives a sound basis.
    let axis = if n[0].abs() <= n[1].abs() && n[0].abs() <= n[2].abs() {
        [1.0, 0.0, 0.0]
    } else if n[1].abs() <= n[2].abs() {
        [0.0, 1.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    let u = cross(n, axis);
    let u = scale(u, FACE_REACH / length(u));
    let v = cross(n, u);
    [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)]
        .map(|(a, b)| add(foot, add(scale(u, a), scale(v, b))))
        .to_vec()
}

/// The part of the convex `face` inside `plane`.
fn cut(face: &[[f32; 3]], plane: &HullPlane) -> Vec<[f32; 3]> {
    let mut out = Vec::with_capacity(face.len().saturating_add(1));
    for (i, &p) in face.iter().enumerate() {
        let q = face
            .get(i.saturating_add(1))
            .or_else(|| face.first())
            .copied()
            .unwrap_or(p);
        let (dp, dq) = (side(plane, p), side(plane, q));
        if dp <= 0.0 {
            out.push(p);
        }
        if (dp < 0.0 && dq > 0.0) || (dp > 0.0 && dq < 0.0) {
            let t = dp / (dp - dq);
            out.push(add(p, scale(sub(q, p), t)));
        }
    }
    out
}

fn side(plane: &HullPlane, p: [f32; 3]) -> f32 {
    dot(plane.normal, p) + plane.distance
}

#[cfg(test)]
mod tests;
