//! The view's top-down footprint: the frustum, eye to far plane, projected
//! onto the ground plane, for the visibility test. Only x and y count; height
//! never takes a cell out of view.
//!
//! It is the convex hull of the eye and the four far corners (a pyramid
//! projects to the hull of its vertices), tested against a cell's rect exactly
//! (separating axes). Terrain hides nothing here.

/// The footprint polygon, counter-clockwise.
#[derive(Debug, Clone, PartialEq)]
pub struct Footprint {
    hull: Vec<[f32; 2]>,
    /// The hull's box `(lo, hi)` (once, not per
    /// [`Footprint::meets`]); `None` for an empty hull.
    bounds: Option<([f32; 2], [f32; 2])>,
}

impl Footprint {
    /// The footprint of `view_proj` (column-major, game world to Vulkan clip,
    /// clip `w` = view depth) from `eye` out to view depth `far`. `None` when
    /// the matrix is singular.
    #[must_use]
    pub fn new(view_proj: &[f32; 16], eye: [f32; 3], far: f32) -> Option<Self> {
        let mut rows = [[0.0_f32; 4]; 4];
        for (col, column) in view_proj.as_chunks::<4>().0.iter().enumerate() {
            for (row, &value) in rows.iter_mut().zip(column) {
                if let Some(slot) = row.get_mut(col) {
                    *slot = value;
                }
            }
        }
        let [x_row, y_row, _, w_row] = rows;
        let mut points = vec![[eye[0], eye[1]]];
        for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            // clip x = sx w, clip y = sy w, w = far.
            let corner = solve3(
                [
                    [x_row[0], x_row[1], x_row[2]],
                    [y_row[0], y_row[1], y_row[2]],
                    [w_row[0], w_row[1], w_row[2]],
                ],
                [sx * far - x_row[3], sy * far - y_row[3], far - w_row[3]],
            )?;
            points.push([corner[0], corner[1]]);
        }
        Some(Self::of_hull(convex_hull(points)))
    }

    /// The footprint of a counter-clockwise `hull`, its box taken once.
    fn of_hull(hull: Vec<[f32; 2]>) -> Self {
        let bounds = hull.first().map(|first| {
            hull.iter().fold((*first, *first), |(lo, hi), p| {
                (
                    [lo[0].min(p[0]), lo[1].min(p[1])],
                    [hi[0].max(p[0]), hi[1].max(p[1])],
                )
            })
        });
        Self { hull, bounds }
    }

    /// The footprint whose polygon is the hull of `points` (tests).
    #[cfg(test)]
    pub(crate) fn from_points(points: Vec<[f32; 2]>) -> Self {
        Self::of_hull(convex_hull(points))
    }

    /// Whether the rect `[x0, y0, x1, y1]` meets the footprint.
    #[must_use]
    pub fn meets(&self, [x0, y0, x1, y1]: [f32; 4]) -> bool {
        // The rect's own axes: the hull's box.
        let Some((lo, hi)) = self.bounds else {
            return false;
        };
        if hi[0] < x0 || lo[0] > x1 || hi[1] < y0 || lo[1] > y1 {
            return false;
        }
        // Each hull edge's outward side: the rect must not lie wholly on it.
        let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
        let next = self.hull.iter().cycle().skip(1);
        self.hull.iter().zip(next).all(|(a, b)| {
            let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
            // Counter-clockwise: inside is to the left, `cross >= 0`.
            corners
                .iter()
                .any(|c| ex.mul_add(c[1] - a[1], -(ey * (c[0] - a[0]))) >= 0.0)
        })
    }
}

/// `matrix x = rhs` by Cramer's rule; `None` when `matrix` is singular.
fn solve3(matrix: [[f32; 3]; 3], rhs: [f32; 3]) -> Option<[f32; 3]> {
    let det = |m: [[f32; 3]; 3]| {
        let [r0, r1, r2] = m;
        r0[0] * (r1[1] * r2[2] - r1[2] * r2[1]) - r0[1] * (r1[0] * r2[2] - r1[2] * r2[0])
            + r0[2] * (r1[0] * r2[1] - r1[1] * r2[0])
    };
    let whole = det(matrix);
    if !whole.is_finite() || whole.abs() <= f32::EPSILON * f32::EPSILON {
        return None;
    }
    let replaced = |col: usize| {
        let mut m = matrix;
        for (row, value) in m.iter_mut().zip(rhs) {
            if let Some(slot) = row.get_mut(col) {
                *slot = value;
            }
        }
        det(m) / whole
    };
    Some([replaced(0), replaced(1), replaced(2)])
}

/// Andrew's monotone chain: the convex hull, counter-clockwise, collinear
/// points dropped.
fn convex_hull(mut points: Vec<[f32; 2]>) -> Vec<[f32; 2]> {
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    points.dedup();
    if points.len() < 3 {
        return points;
    }
    let cross = |o: [f32; 2], a: [f32; 2], b: [f32; 2]| {
        (a[0] - o[0]).mul_add(b[1] - o[1], -((a[1] - o[1]) * (b[0] - o[0])))
    };
    let mut hull: Vec<[f32; 2]> = Vec::with_capacity(points.len().saturating_mul(2));
    let chain = |hull: &mut Vec<[f32; 2]>, order: &mut dyn Iterator<Item = &[f32; 2]>| {
        let floor = hull.len().saturating_add(1);
        for &p in order {
            while hull.len() > floor {
                let (Some(&a), Some(&b)) = (
                    hull.len().checked_sub(2).and_then(|i| hull.get(i)),
                    hull.last(),
                ) else {
                    break;
                };
                if cross(a, b, p) > 0.0 {
                    break;
                }
                hull.pop();
            }
            hull.push(p);
        }
        hull.pop();
    };
    chain(&mut hull, &mut points.iter());
    chain(&mut hull, &mut points.iter().rev());
    hull
}

#[cfg(test)]
mod tests {
    use super::Footprint;

    /// A camera at the origin, 10 up (the game's up is -Z), looking along +y and
    /// pitched down: a 90-degree horizontal and vertical view, far 1000.
    /// Built by hand: clip x = view x, clip y = view y, clip w = view depth.
    fn footprint() -> Footprint {
        let pitch: f32 = 0.3;
        let (s, c) = pitch.sin_cos();
        // View axes in world: right +x; forward (0, c, s), down being +z;
        // up (0, s, -c).
        let right = [1.0, 0.0, 0.0];
        let fwd = [0.0, c, s];
        let up = [0.0, s, -c];
        let eye = [0.0, 0.0, -10.0];
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        // Rows x = right, y = up, z = forward (unused here), w = forward.
        let rows = [right, up, fwd, fwd];
        let mut m = [0.0_f32; 16];
        for (col, column) in m.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            for (row, slot) in column.iter_mut().enumerate() {
                let axis = rows[row];
                *slot = if col < 3 { axis[col] } else { -dot(axis, eye) };
            }
        }
        Footprint::new(&m, eye, 1000.0).expect("an invertible view")
    }

    /// **THE FOOTPRINT IS THE VIEW'S WEDGE ON THE GROUND, HEIGHT IGNORED**. The
    /// far corners land at x = +-1000, y = 659.5 / 1250.5, so the wedge's sides
    /// are y = 0.6595 |x|: a cell ahead is in; one behind, beside the wedge, or
    /// past the far plane is out; one straddling a side is in. **Fails if** the
    /// hull misses the eye or a far corner, or the separating test is inverted.
    #[test]
    fn the_footprint_is_the_wedge_ahead() {
        let f = footprint();
        assert!(f.meets([-50.0, 400.0, 50.0, 500.0]), "ahead");
        assert!(f.meets([-5.0, -5.0, 5.0, 5.0]), "under the eye");
        assert!(!f.meets([-50.0, -500.0, 50.0, -400.0]), "behind");
        assert!(!f.meets([-500.0, 100.0, -400.0, 200.0]), "beside, near");
        assert!(f.meets([-400.0, 500.0, -380.0, 520.0]), "inside, far left");
        assert!(
            f.meets([590.0, 595.0, 700.0, 700.0]),
            "straddling the right side"
        );
        assert!(
            !f.meets([-50.0, 2000.0, 50.0, 2100.0]),
            "past the far plane"
        );
    }
}
