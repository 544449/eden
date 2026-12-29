//! The ground a ring is drawn on: the terrain's triangles, kept on the CPU so
//! the triangles under one circle can be taken each frame — as the client does
//! — and, for an agent on a prop plane, each plane's collision-path triangles
//! (the client takes the triangles of the plane's prop's collision geoset that
//! a vertical cylinder of the ring's radius meets). Eden's own, for both: a
//! triangle is taken when its box meets the circle's square, and the shader
//! cuts the circle per pixel.
//!
//! # Input bounds
//!
//! Built from a [`TerrainMesh`], which `terrain::build*` already validated.
//! The walk is still defensive, because a patch's bytes are plain slices: the
//! minimum valid patch is one triangle; a vertex record shorter than its
//! position, an index past the vertex count, a non-`u16` index width or a
//! trailing partial index is **skipped**, never read past. The allocation is
//! bounded by the mesh: one `[f32; 3]` per vertex and one `u16` per index.

use crate::terrain::{TerrainMesh, TerrainPatch};

/// Bytes in one little-endian `f32`.
const F32_BYTES: usize = 4;
/// Bytes in one terrain index (`u16`, `terrain::pass::upload_patch`).
const INDEX_BYTES: usize = 2;
/// Corners in a triangle.
const CORNERS: usize = 3;
/// Bytes in one position: three `f32`s.
const POSITION_BYTES: usize = 12;

/// The side of a [`TriangleGrid`] cell, world units: two terrain cells (96
/// units each), so a shadow's or a ring's square meets a handful.
const GRID_CELL: f32 = 192.0;
/// The most cells along one side of a patch's [`TriangleGrid`] (a wider patch
/// takes wider cells).
const GRID_MAX_SIDE: u16 = 256;

/// One patch: its box, positions and triangle-list indices.
#[derive(Debug, Clone)]
struct GroundPatch {
    min: [f32; 3],
    max: [f32; 3],
    positions: Vec<[f32; 3]>,
    indices: Vec<u16>,
    grid: TriangleGrid,
}

impl GroundPatch {
    fn new(positions: Vec<[f32; 3]>, indices: Vec<u16>) -> Self {
        let (min, max) = bounds(&positions);
        let grid = TriangleGrid::new(&positions, &indices, (min, max));
        Self {
            min,
            max,
            positions,
            indices,
            grid,
        }
    }

    /// Triangle `t`'s corners; `None` for an index past the positions.
    fn corners(&self, t: usize) -> Option<[[f32; 3]; CORNERS]> {
        let first = t.checked_mul(CORNERS)?;
        let tri = self.indices.get(first..first.checked_add(CORNERS)?)?;
        let mut out = [[0.0; 3]; CORNERS];
        for (slot, &i) in out.iter_mut().zip(tri) {
            *slot = *self.positions.get(usize::from(i))?;
        }
        Some(out)
    }
}

/// **A patch's triangles binned by
/// the cell of their box's low corner**, so a query reads the cells its
/// square meets (widened by the largest triangle) instead of every triangle
/// of every patch it meets. Each agent shadow queried a whole 8192-triangle
/// patch, with an allocation per triangle: ~0.6 ms a shadow, 18 shadows
/// 10-13 ms of `cpu_record_world`. The same triangles come back in the same
/// order: the candidates are sorted by triangle and take the same box test.
#[derive(Debug, Clone, Default)]
struct TriangleGrid {
    origin: [f32; 2],
    cell: [f32; 2],
    /// Cells per side; `[0, 0]` when the patch's box is not finite (every
    /// query then tests every triangle, as before the grid).
    side: [u16; 2],
    /// The widest triangle box along each axis.
    reach: [f32; 2],
    /// Cell `c`'s triangles are `triangles[starts[c]..starts[c + 1]]`.
    starts: Vec<u32>,
    triangles: Vec<u32>,
    /// Triangles whose box is not finite: tested by every query.
    loose: Vec<u32>,
}

impl TriangleGrid {
    fn new(positions: &[[f32; 3]], indices: &[u16], (min, max): ([f32; 3], [f32; 3])) -> Self {
        let origin = [min[0], min[1]];
        let extent = [max[0] - min[0], max[1] - min[1]];
        let count = triangles(indices.len());
        if !extent.iter().all(|e| e.is_finite() && *e >= 0.0) || u32::try_from(count).is_err() {
            return Self::default();
        }
        let cell = extent.map(|e| (e / f32::from(GRID_MAX_SIDE)).max(GRID_CELL));
        let mut grid = Self {
            origin,
            cell,
            side: [GRID_MAX_SIDE; 2],
            ..Self::default()
        };
        grid.side = [
            grid.index(max[0], 0).saturating_add(1),
            grid.index(max[1], 1).saturating_add(1),
        ];
        let cells = usize::from(grid.side[0]).saturating_mul(usize::from(grid.side[1]));
        let mut cell_of = Vec::with_capacity(count);
        let mut counts = vec![0_u32; cells];
        for (t, tri) in indices.as_chunks::<CORNERS>().0.iter().enumerate() {
            let corners: Option<Vec<[f32; 3]>> = tri
                .iter()
                .map(|&i| positions.get(usize::from(i)).copied())
                .collect();
            let Some(corners) = corners else {
                cell_of.push(None);
                continue;
            };
            let (lo, hi) = bounds(&corners);
            if !lo.iter().chain(&hi).all(|v| v.is_finite()) {
                grid.loose.extend(u32::try_from(t));
                cell_of.push(None);
                continue;
            }
            grid.reach[0] = grid.reach[0].max(hi[0] - lo[0]);
            grid.reach[1] = grid.reach[1].max(hi[1] - lo[1]);
            let c = grid.cell_at([lo[0], lo[1]]);
            if let Some(n) = counts.get_mut(c) {
                *n = n.saturating_add(1);
            }
            cell_of.push(Some(c));
        }
        grid.starts = std::iter::once(0)
            .chain(counts.iter().scan(0_u32, |sum, &n| {
                *sum = sum.saturating_add(n);
                Some(*sum)
            }))
            .collect();
        let mut next: Vec<u32> = grid.starts.iter().take(cells).copied().collect();
        grid.triangles = vec![0; grid.starts.last().map_or(0, |&n| n as usize)];
        for (t, c) in cell_of.iter().enumerate() {
            let (Some(c), Ok(t)) = (c, u32::try_from(t)) else {
                continue;
            };
            if let Some(at) = next.get_mut(*c) {
                if let Some(slot) = grid.triangles.get_mut(*at as usize) {
                    *slot = t;
                }
                *at = at.saturating_add(1);
            }
        }
        grid
    }

    /// The cell index along `axis` of coordinate `v`, clamped to the grid.
    fn index(&self, v: f32, axis: usize) -> u16 {
        let (Some(&origin), Some(&cell), Some(&side)) = (
            self.origin.get(axis),
            self.cell.get(axis),
            self.side.get(axis),
        ) else {
            return 0;
        };
        let f = (v - origin) / cell;
        let last = side.saturating_sub(1);
        if f.is_nan() || f <= 0.0 {
            return 0;
        }
        if f >= f32::from(last) {
            return last;
        }
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "guarded to 0.0 < f < 65535.0 immediately above"
        )]
        {
            f as u16
        }
    }

    fn cell_at(&self, [x, y]: [f32; 2]) -> usize {
        usize::from(self.index(y, 1))
            .saturating_mul(usize::from(self.side[0]))
            .saturating_add(usize::from(self.index(x, 0)))
    }

    /// Appends, sorted, every triangle whose box can meet the square
    /// `lo..hi`; `false` when the caller must test every triangle (no grid,
    /// or a square that is not finite).
    fn candidates(&self, lo: [f32; 2], hi: [f32; 2], found: &mut Vec<u32>) -> bool {
        if self.side[0] == 0 || !lo.iter().chain(&hi).all(|v| v.is_finite()) {
            return false;
        }
        // One cell more below: the reach's subtraction rounds.
        let x0 = self.index(lo[0] - self.reach[0], 0).saturating_sub(1);
        let y0 = self.index(lo[1] - self.reach[1], 1).saturating_sub(1);
        let (x1, y1) = (self.index(hi[0], 0), self.index(hi[1], 1));
        let row = usize::from(self.side[0]);
        for y in usize::from(y0)..=usize::from(y1) {
            let base = y.saturating_mul(row);
            let (first, last) = (
                base.saturating_add(usize::from(x0)),
                base.saturating_add(usize::from(x1)),
            );
            let (Some(&start), Some(&end)) = (
                self.starts.get(first),
                self.starts.get(last.saturating_add(1)),
            ) else {
                continue;
            };
            found.extend_from_slice(
                self.triangles
                    .get(start as usize..end as usize)
                    .unwrap_or_default(),
            );
        }
        found.extend_from_slice(&self.loose);
        found.sort_unstable();
        true
    }
}

/// The terrain's triangles, for [`RingGround::query`], and each prop plane's
/// collision-path triangles, for [`RingGround::query_plane`].
#[derive(Debug, Clone, Default)]
pub struct RingGround {
    patches: Vec<GroundPatch>,
    /// Per prop plane, its triangles as one patch (world space).
    planes: std::collections::BTreeMap<u32, GroundPatch>,
}

/// Counts of what [`RingGround::from_terrain`] kept and dropped.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GroundStats {
    /// Patches kept.
    pub patches: usize,
    /// Triangles kept.
    pub triangles: usize,
    /// Patches dropped whole: not `u16`-indexed, or no whole vertex.
    pub dropped_patches: usize,
    /// Triangles dropped: an index past the patch's vertex count.
    pub dropped_triangles: usize,
}

impl RingGround {
    /// Takes the positions and indices of every patch of `mesh`.
    #[must_use]
    pub fn from_terrain(mesh: &TerrainMesh) -> (Self, GroundStats) {
        let mut stats = GroundStats::default();
        let mut patches = Vec::with_capacity(mesh.patches().len());
        for patch in mesh.patches() {
            match ground_patch(patch, &mut stats) {
                Some(kept) => {
                    stats.patches = stats.patches.saturating_add(1);
                    stats.triangles = stats
                        .triangles
                        .saturating_add(triangles(kept.indices.len()));
                    patches.push(kept);
                }
                None => stats.dropped_patches = stats.dropped_patches.saturating_add(1),
            }
        }
        (
            Self {
                patches,
                planes: std::collections::BTreeMap::new(),
            },
            stats,
        )
    }

    /// Replaces the prop planes' triangles: per path plane, its world-space
    /// corners, three per triangle (a trailing partial triangle is dropped).
    /// Returns how many triangles it kept.
    pub fn set_planes(&mut self, planes: Vec<(u32, Vec<[f32; 3]>)>) -> usize {
        self.planes.clear();
        let mut kept = 0_usize;
        for (plane, mut corners) in planes {
            let whole = triangles(corners.len()).saturating_mul(CORNERS);
            corners.truncate(whole);
            if corners.is_empty() {
                continue;
            }
            let mut indices: Vec<u16> = (0..corners.len())
                .map_while(|i| u16::try_from(i).ok())
                .collect();
            // A plane past `u16` corners keeps its first whole triangles.
            indices.truncate(triangles(indices.len()).saturating_mul(CORNERS));
            kept = kept.saturating_add(triangles(indices.len()));
            self.planes
                .insert(plane, GroundPatch::new(corners, indices));
        }
        kept
    }

    /// This terrain with `old`'s prop planes (a terrain reload keeps them).
    #[must_use]
    pub fn with_planes_of(mut self, old: Self) -> Self {
        self.planes = old.planes;
        self
    }

    /// [`Self::query`] on prop plane `plane`'s triangles alone — as the client:
    /// a plane `!= 0` takes the prop geometry and never the terrain. `0` for a
    /// plane with none.
    pub fn query_plane(
        &self,
        plane: u32,
        centre: [f32; 2],
        radius: f32,
        out: &mut Vec<[f32; 3]>,
    ) -> usize {
        let Some(patch) = self.planes.get(&plane) else {
            return 0;
        };
        query_patches(std::slice::from_ref(patch), centre, radius, out)
    }

    /// Whether any triangle is held.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.patches.is_empty()
    }

    /// Appends to `out`, as an unindexed triangle list, every triangle whose
    /// box meets the square `centre ± radius`; returns how many it appended.
    /// Eden's own: box overlap, with the circle cut per pixel by the shader.
    pub fn query(&self, centre: [f32; 2], radius: f32, out: &mut Vec<[f32; 3]>) -> usize {
        query_patches(&self.patches, centre, radius, out)
    }
}

/// [`RingGround::query`] over `patches`.
fn query_patches(
    patches: &[GroundPatch],
    centre: [f32; 2],
    radius: f32,
    out: &mut Vec<[f32; 3]>,
) -> usize {
    let [cx, cy] = centre;
    let (lo, hi) = ([cx - radius, cy - radius], [cx + radius, cy + radius]);
    let before = out.len();
    let mut found = Vec::new();
    for patch in patches {
        if !overlaps(patch.min, patch.max, lo, hi) {
            continue;
        }
        let mut take = |t: usize| {
            let Some(corners) = patch.corners(t) else {
                return;
            };
            let (min, max) = bounds(&corners);
            if overlaps(min, max, lo, hi) {
                out.extend(corners);
            }
        };
        found.clear();
        if patch.grid.candidates(lo, hi, &mut found) {
            for &t in &found {
                take(t as usize);
            }
        } else {
            (0..triangles(patch.indices.len())).for_each(take);
        }
    }
    triangles(out.len().saturating_sub(before))
}

/// Whole triangles in `corners` corners.
const fn triangles(corners: usize) -> usize {
    match corners.checked_div(CORNERS) {
        Some(n) => n,
        None => 0,
    }
}

/// Whether the xy of box `min..max` meets the square `lo..hi`.
fn overlaps(min: [f32; 3], max: [f32; 3], lo: [f32; 2], hi: [f32; 2]) -> bool {
    let [min_x, min_y, _] = min;
    let [max_x, max_y, _] = max;
    let [lo_x, lo_y] = lo;
    let [hi_x, hi_y] = hi;
    min_x <= hi_x && max_x >= lo_x && min_y <= hi_y && max_y >= lo_y
}

fn bounds(points: &[[f32; 3]]) -> ([f32; 3], [f32; 3]) {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for point in points {
        for ((lo, hi), &v) in min.iter_mut().zip(max.iter_mut()).zip(point) {
            *lo = lo.min(v);
            *hi = hi.max(v);
        }
    }
    (min, max)
}

/// One patch's positions and in-range triangles, or `None` to drop it.
fn ground_patch(patch: &TerrainPatch, stats: &mut GroundStats) -> Option<GroundPatch> {
    let desc = patch.desc();
    if usize::from(desc.index_width) != INDEX_BYTES {
        return None;
    }
    let stride = usize::from(desc.stride.get());
    let offset = usize::from(desc.position_offset);
    let positions: Vec<[f32; 3]> = patch
        .vertices()
        .chunks_exact(stride)
        .filter_map(|vertex| position(vertex, offset))
        .collect();
    if positions.is_empty() {
        return None;
    }
    let raw: Vec<u16> = patch
        .indices()
        .as_chunks::<INDEX_BYTES>()
        .0
        .iter()
        .map(|b| {
            u16::from_le_bytes([
                b.first().copied().unwrap_or(0),
                b.get(1).copied().unwrap_or(0),
            ])
        })
        .collect();
    let mut indices = Vec::with_capacity(raw.len());
    for tri in raw.as_chunks::<CORNERS>().0 {
        if tri.iter().all(|&i| usize::from(i) < positions.len()) {
            indices.extend_from_slice(tri);
        } else {
            stats.dropped_triangles = stats.dropped_triangles.saturating_add(1);
        }
    }
    Some(GroundPatch::new(positions, indices))
}

/// The three `f32`s at `offset`, or `None` when the record is too short.
fn position(vertex: &[u8], offset: usize) -> Option<[f32; 3]> {
    let bytes = vertex.get(offset..offset.checked_add(POSITION_BYTES)?)?;
    let mut out = [0.0_f32; 3];
    for (slot, chunk) in out.iter_mut().zip(bytes.as_chunks::<F32_BYTES>().0.iter()) {
        *slot = f32::from_le_bytes(*chunk);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::expect_used,
        clippy::cast_precision_loss,
        clippy::arithmetic_side_effects
    )]

    use super::{RingGround, TriangleGrid};
    use crate::terrain::{GridPlacement, HeightGrid, build};

    /// **The grid hands back exactly the triangles, in the order, the
    /// whole-patch scan did**, for squares across a map-sized patch (8192
    /// triangles, uneven heights) and on a prop plane of wide triangles.
    /// **Fails on** a grid that drops a triangle a square meets (the widest
    /// triangle's reach not read, or the low-side margin lost) or changes the
    /// draw order.
    #[test]
    fn the_grid_query_takes_what_the_scan_took() {
        let side = 129_u32;
        let heights: Vec<f32> = (0..side * side)
            .map(|i| ((i % 37) as f32 * 0.7).sin() * 300.0)
            .collect();
        let grid = HeightGrid::new(&heights, side, side).expect("a grid");
        let placement = GridPlacement::new(
            [0.0, 0.0, 0.0],
            [96.0, 0.0, 0.0],
            [0.0, -96.0, 0.0],
            [0.0, 0.0, 1.0],
        )
        .expect("a placement");
        let (mut ground, stats) =
            RingGround::from_terrain(&build(&grid, &placement, 64).expect("a mesh"));
        assert_eq!(stats.patches, 4);
        // A deck of wide triangles, and one far longer than the grid's cell.
        let deck = vec![
            [0.0, 0.0, -50.0],
            [3000.0, 0.0, -50.0],
            [3000.0, -40.0, -50.0],
            [100.0, -100.0, -60.0],
            [300.0, -100.0, -60.0],
            [300.0, -300.0, -60.0],
        ];
        ground.set_planes(vec![(7, deck)]);
        let mut scan = ground.clone();
        for patch in scan.patches.iter_mut().chain(scan.planes.values_mut()) {
            patch.grid = TriangleGrid::default();
        }
        assert!(
            ground.patches.iter().all(|p| p.grid.side[0] > 1),
            "the terrain patches are binned"
        );
        let (mut got, mut want) = (Vec::new(), Vec::new());
        let mut checked = 0;
        for i in 0..400_u32 {
            let centre = [
                (i * 7919 % 12500) as f32 - 100.0,
                -((i * 104_729 % 12500) as f32) + 100.0,
            ];
            let radius = [3.0, 40.0, 150.0, 700.0][(i % 4) as usize];
            got.clear();
            want.clear();
            let n = ground.query(centre, radius, &mut got);
            assert_eq!(n, scan.query(centre, radius, &mut want));
            assert_eq!(got, want, "{centre:?} r {radius}");
            checked += n;
        }
        assert!(checked > 10_000, "the squares met the ground: {checked}");
        // The long deck triangle from its far end: its box starts 2900 west.
        for centre in [[2990.0, -20.0], [1500.0, -10.0], [200.0, -200.0]] {
            got.clear();
            want.clear();
            let n = ground.query_plane(7, centre, 5.0, &mut got);
            assert_eq!(n, scan.query_plane(7, centre, 5.0, &mut want));
            assert_eq!(n, 1, "{centre:?}");
            assert_eq!(got, want);
        }
    }
}
