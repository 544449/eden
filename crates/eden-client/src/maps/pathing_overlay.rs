//! The pathing-map overlay's model: one
//! per map, built once off the UI thread from [`MapPhysics`], renderer-neutral,
//! so the compass, the mission map and the world map each draw it through
//! their own projection and clip.
//!
//! - **Mesh**: every trapezoid of every plane as two triangles, split as
//!   GWToolbox's `PmapRenderer::Initialize` splits it (`XTL,YT / XTR,YT /
//!   XBL,YB` and `XBL,YB / XTR,YT / XBR,YB`), indexed over its four corners. A
//!   zero-height trapezoid (`y_top == y_bottom`) is skipped (OURS: it covers
//!   nothing; GWToolbox emits it).
//! - **Height** (no trapezoid carries a z, `eden_assets::map::path`): plane 0
//!   and an unbound plane on the terrain ([`MapPhysics::terrain_height`]); a
//!   bound plane on its prop's collision geoset `layer`
//!   ([`MapPhysics::plane_floor`]), flat at the prop's height when that did not
//!   read. [`PlaneMesh::mean_height`] is its corners' mean (z grows down).
//! - **Outline**: the walkable region's border, not every seam: a trapezoid's
//!   left and right edges (no neighbour link runs across them) and the parts
//!   of its top / bottom edge no `above` / `below` neighbour covers.
//! - **Bins**: [`BIN_SIZE`] squares over the bounds, each listing the
//!   trapezoid ranges overlapping it, for the compass's cull.
//!
//! Source: the two-triangle split is GWToolbox++'s
//! `Widgets/Minimap/PmapRenderer.cpp` (`upstream/dev`). The rest is Eden-original (OURS).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use eden_assets::map::path::{PlaneBinding, Trapezoid};
use eden_store::AssetSource;

use crate::props::physics::{MapPhysics, height_on};

pub mod draw;
pub mod ramp;

pub use ramp::{GroundHeights, HeightRange};
#[cfg(test)]
mod tests;

/// A cull bin's side, world units.
pub const BIN_SIZE: f32 = 2048.0;
/// The most bins along one side (a malformed huge extent).
const MAX_BINS_SIDE: usize = 512;

/// Where a plane's heights come from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HeightSource {
    /// The terrain heightfield (plane 0, or an unbound plane).
    Terrain,
    /// The bound prop's collision geoset.
    Geoset,
    /// Flat at this height: the bound prop's model or geoset did not read.
    Flat(f32),
}

/// One path plane's triangles and outline, world space.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaneMesh {
    /// The plane's index in the `Path` chunk (0: the ground).
    pub plane: u32,
    /// Its prop binding.
    pub binding: Option<PlaneBinding>,
    /// Where its heights come from.
    pub height: HeightSource,
    /// The mean of its corners' heights (z grows down); `0` with none.
    pub mean_height: f32,
    /// Four corners per kept trapezoid: top-left, top-right, bottom-left,
    /// bottom-right, `[x, y, z]`.
    pub vertices: Vec<[f32; 3]>,
    /// Six indices per kept trapezoid: two triangles.
    pub indices: Vec<u32>,
    /// The boundary edges, `[x, y, z]` ends.
    pub outline: Vec<[[f32; 3]; 2]>,
    /// Kept trapezoid `k`'s edges are `outline[outline_start[k]..outline_start[k + 1]]`.
    pub outline_start: Vec<u32>,
}

impl PlaneMesh {
    /// Kept trapezoids.
    #[must_use]
    pub const fn trapezoids(&self) -> usize {
        self.vertices.len().div_euclid(4)
    }

    /// The triangles' indices of kept trapezoids `range`.
    #[must_use]
    pub fn indices_of(&self, range: TrapRange) -> &[u32] {
        let first = (range.first as usize).saturating_mul(6);
        let end = first.saturating_add((range.count as usize).saturating_mul(6));
        self.indices.get(first..end).unwrap_or_default()
    }

    /// The boundary edges of kept trapezoids `range`.
    #[must_use]
    pub fn outline_of(&self, range: TrapRange) -> &[[[f32; 3]; 2]] {
        let at = |k: u32| self.outline_start.get(k as usize).map(|&i| i as usize);
        let (Some(first), Some(end)) =
            (at(range.first), at(range.first.saturating_add(range.count)))
        else {
            return &[];
        };
        self.outline.get(first..end).unwrap_or_default()
    }
}

/// A run of kept trapezoids of one plane: `planes[plane]`'s `first..first + count`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrapRange {
    /// The index into [`PathingOverlay::planes`].
    pub plane: u32,
    /// The first kept trapezoid.
    pub first: u32,
    /// How many.
    pub count: u32,
}

/// What a build measured.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OverlayStats {
    /// Planes.
    pub planes: usize,
    /// Trapezoids kept.
    pub trapezoids: usize,
    /// Zero-height trapezoids skipped.
    pub skipped: usize,
    /// Vertices.
    pub vertices: usize,
    /// Triangles.
    pub triangles: usize,
    /// Boundary edges.
    pub edges: usize,
    /// Bound planes drawn flat (their prop's geoset did not read).
    pub flat_planes: usize,
    /// Reading the map's physics.
    pub load: Duration,
    /// Building the overlay from it.
    pub build: Duration,
}

impl OverlayStats {
    /// One line for a window or a log.
    #[must_use]
    pub fn line(&self) -> String {
        format!(
            "pathing: {} planes, {} trapezoids ({} zero-height skipped), {} vertices, {} triangles, \
             {} outline edges, {} flat planes; load {:.1} ms, build {:.1} ms",
            self.planes,
            self.trapezoids,
            self.skipped,
            self.vertices,
            self.triangles,
            self.edges,
            self.flat_planes,
            self.load.as_secs_f64() * 1000.0,
            self.build.as_secs_f64() * 1000.0,
        )
    }
}

/// One map's pathing overlay.
#[derive(Clone, Debug, PartialEq)]
pub struct PathingOverlay {
    /// The map's file id.
    pub map: u32,
    /// One mesh per path plane, in `Path` chunk order (0: the ground).
    pub planes: Vec<PlaneMesh>,
    /// `[x0, y0, x1, y1]` of every kept trapezoid; `None` with none.
    pub bounds: Option<[f32; 4]>,
    /// Bin columns.
    pub columns: usize,
    /// Bin rows.
    pub rows: usize,
    /// Row-major bins from `bounds`' min corner, each its trapezoid ranges.
    pub bins: Vec<Vec<TrapRange>>,
    /// What the build measured.
    pub stats: OverlayStats,
    /// The terrain per ground cell, for the ground's gradient; `None` on a
    /// map without terrain or trapezoids.
    pub ground: Option<GroundHeights>,
    /// Every plane's height span, for one ramp over the map.
    pub range: HeightRange,
    /// The map's prop tag table, for the live blocked planes
    /// ([`Self::blocked_planes`]).
    pub tags: BTreeMap<u16, u16>,
}

impl PathingOverlay {
    /// The planes the props' live states close (`StoC 273 PropState`'s
    /// merged bits by tag; `eden_pathing::blocked`'s rule): the upper
    /// planes bound to a closed `(prop, layer)`. Plane 0 is never closed.
    #[must_use]
    pub fn blocked_planes(&self, states: &BTreeMap<u16, u32>) -> BTreeSet<u32> {
        if states.is_empty() {
            return BTreeSet::new();
        }
        let closed = eden_pathing::blocked::closed_layers(&self.tags, states);
        self.planes
            .iter()
            .filter(|p| p.plane != 0)
            .filter(|p| {
                p.binding
                    .is_some_and(|b| closed.contains(&(b.prop, b.layer)))
            })
            .map(|p| p.plane)
            .collect()
    }

    /// Reads map `map`'s physics and builds its overlay: call from a worker
    /// ([`PathingOverlayBuild`]).
    ///
    /// # Errors
    ///
    /// The map's props or its `Path` chunk will not read.
    pub fn load(source: &dyn AssetSource, map: u32) -> Result<Self, &'static str> {
        let started = Instant::now();
        let physics = MapPhysics::load(source, map)?;
        let load = started.elapsed();
        let mut overlay = Self::from_physics(&physics)?;
        overlay.stats.load = load;
        Ok(overlay)
    }

    /// The overlay of a read map.
    ///
    /// # Errors
    ///
    /// The map has no `Path` chunk.
    pub fn from_physics(physics: &MapPhysics) -> Result<Self, &'static str> {
        let started = Instant::now();
        let path = physics.path().ok_or("no Path chunk")?;
        let mut skipped = 0_usize;
        let mut flat_planes = 0_usize;
        let mut planes = Vec::with_capacity(path.planes.len());
        for (index, data) in path.planes.iter().enumerate() {
            let plane = u32::try_from(index).map_err(|_| "too many planes")?;
            let floor = (plane != 0).then(|| physics.plane_floor(plane)).flatten();
            let terrain = |x: f32, y: f32| physics.terrain_height(x, y);
            let (mesh, gone) = lifted_mesh(plane, data.binding, &data.trapezoids, floor, &terrain);
            if matches!(mesh.height, HeightSource::Flat(_)) {
                flat_planes = flat_planes.saturating_add(1);
            }
            skipped = skipped.saturating_add(gone);
            planes.push(mesh);
        }
        let mut overlay = assemble(physics.map(), planes);
        overlay.ground = overlay
            .bounds
            .filter(|_| physics.has_terrain())
            .map(|b| GroundHeights::sample(b, &|x, y| physics.terrain_height(x, y)));
        // `assemble` spans the walkable corners only: the terrain's cells
        // outside the walkable region (a map's void reads 5000 on Kamadan)
        // would squeeze the walkable heights into one end of the ramp.
        overlay.tags = physics.tags().clone();
        overlay.stats.skipped = skipped;
        overlay.stats.flat_planes = flat_planes;
        overlay.stats.build = started.elapsed();
        Ok(overlay)
    }

    /// The trapezoid ranges overlapping `area` (`[x0, y0, x1, y1]`), each
    /// trapezoid once, by plane then index.
    #[must_use]
    pub fn ranges_in(&self, area: [f32; 4]) -> Vec<TrapRange> {
        let Some([x0, y0, ..]) = self.bounds else {
            return Vec::new();
        };
        let (Some(c0), Some(r0)) = (
            bin_index(area[0] - x0, self.columns),
            bin_index(area[1] - y0, self.rows),
        ) else {
            return Vec::new();
        };
        let (Some(c1), Some(r1)) = (
            bin_index(area[2] - x0, self.columns),
            bin_index(area[3] - y0, self.rows),
        ) else {
            return Vec::new();
        };
        let mut runs: Vec<TrapRange> = (r0..=r1)
            .flat_map(|row| (c0..=c1).map(move |column| bin_at(row, column, self.columns)))
            .filter_map(|bin| self.bins.get(bin))
            .flatten()
            .copied()
            .collect();
        runs.sort_unstable_by_key(|r| (r.plane, r.first));
        // A trapezoid over several bins is in each of their lists: union the runs.
        let mut merged: Vec<TrapRange> = Vec::with_capacity(runs.len());
        for run in runs {
            match merged.last_mut() {
                Some(last)
                    if last.plane == run.plane
                        && run.first <= last.first.saturating_add(last.count) =>
                {
                    let end = last
                        .first
                        .saturating_add(last.count)
                        .max(run.first.saturating_add(run.count));
                    last.count = end.saturating_sub(last.first);
                }
                _ => merged.push(run),
            }
        }
        merged
    }
}

/// Bin `(row, column)`'s index in the row-major list.
const fn bin_at(row: usize, column: usize, columns: usize) -> usize {
    row.saturating_mul(columns).saturating_add(column)
}

/// The bin holding offset `offset` from the bounds' min corner, clamped into
/// `0..len`; `None` for a NaN.
fn bin_index(offset: f32, len: usize) -> Option<usize> {
    if offset.is_nan() || len == 0 {
        return None;
    }
    let last = len.saturating_sub(1);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "clamped into 0..=last before the cast"
    )]
    let bin = (offset / BIN_SIZE).floor().clamp(0.0, last as f32) as usize;
    Some(bin.min(last))
}

/// Plane `plane`'s mesh, lifted as the client walks it: on its bound
/// prop's collision geoset (`floor`: the placed triangles and the prop's
/// height; `height_on` under each corner), flat at the prop's height when
/// that geoset did not read (no triangles), on `terrain` with no binding.
pub fn lifted_mesh(
    plane: u32,
    binding: Option<PlaneBinding>,
    trapezoids: &[Trapezoid],
    floor: Option<(Vec<[[f32; 3]; 3]>, f32)>,
    terrain: &dyn Fn(f32, f32) -> f32,
) -> (PlaneMesh, usize) {
    match floor {
        Some((triangles, prop_z)) if triangles.is_empty() => {
            let flat = |_: f32, _: f32| prop_z;
            plane_mesh(
                plane,
                binding,
                trapezoids,
                HeightSource::Flat(prop_z),
                &flat,
            )
        }
        Some((triangles, prop_z)) => {
            let lift = |x: f32, y: f32| height_on(&triangles, x, y).unwrap_or(prop_z);
            plane_mesh(plane, binding, trapezoids, HeightSource::Geoset, &lift)
        }
        None => plane_mesh(plane, binding, trapezoids, HeightSource::Terrain, terrain),
    }
}

/// Plane `plane`'s mesh from `trapezoids`, corners lifted by `lift`, and how
/// many zero-height trapezoids it skipped.
pub fn plane_mesh(
    plane: u32,
    binding: Option<PlaneBinding>,
    trapezoids: &[Trapezoid],
    height: HeightSource,
    lift: &dyn Fn(f32, f32) -> f32,
) -> (PlaneMesh, usize) {
    let mut mesh = PlaneMesh {
        plane,
        binding,
        height,
        mean_height: 0.0,
        vertices: Vec::with_capacity(trapezoids.len().saturating_mul(4)),
        indices: Vec::with_capacity(trapezoids.len().saturating_mul(6)),
        outline: Vec::new(),
        outline_start: vec![0],
    };
    let mut skipped = 0_usize;
    let lifted = |x: f32, y: f32| [x, y, lift(x, y)];
    for t in trapezoids {
        if t.y_top.total_cmp(&t.y_bottom).is_eq() {
            skipped = skipped.saturating_add(1);
            continue;
        }
        let Ok(base) = u32::try_from(mesh.vertices.len()) else {
            break;
        };
        mesh.vertices.extend([
            lifted(t.x_top_left, t.y_top),
            lifted(t.x_top_right, t.y_top),
            lifted(t.x_bottom_left, t.y_bottom),
            lifted(t.x_bottom_right, t.y_bottom),
        ]);
        // GWToolbox's split: TL, TR, BL then BL, TR, BR.
        mesh.indices
            .extend([0, 1, 2, 2, 1, 3].map(|i| base.saturating_add(i)));
        for [a, b] in boundary(t, trapezoids) {
            mesh.outline.push([lifted(a[0], a[1]), lifted(b[0], b[1])]);
        }
        mesh.outline_start
            .push(u32::try_from(mesh.outline.len()).unwrap_or(u32::MAX));
    }
    if !mesh.vertices.is_empty() {
        let sum: f64 = mesh.vertices.iter().map(|v| f64::from(v[2])).sum();
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_precision_loss,
            reason = "a mean of f32 heights"
        )]
        let mean = (sum / mesh.vertices.len() as f64) as f32;
        mesh.mean_height = mean;
    }
    (mesh, skipped)
}

/// `t`'s boundary edges, `[x, y]` ends: its left and right edges, and the
/// parts of its top / bottom edge its `above` / `below` neighbours in
/// `plane` do not cover.
fn boundary(t: &Trapezoid, plane: &[Trapezoid]) -> Vec<[[f32; 2]; 2]> {
    let mut edges = vec![
        [[t.x_top_left, t.y_top], [t.x_bottom_left, t.y_bottom]],
        [[t.x_top_right, t.y_top], [t.x_bottom_right, t.y_bottom]],
    ];
    let cover = |links: [Option<u32>; 2], top: bool| {
        links
            .into_iter()
            .flatten()
            .filter_map(|n| plane.get(n as usize))
            .map(move |n| {
                if top {
                    [n.x_bottom_left, n.x_bottom_right]
                } else {
                    [n.x_top_left, n.x_top_right]
                }
            })
            .collect::<Vec<_>>()
    };
    let top = uncovered([t.x_top_left, t.x_top_right], cover(t.above(), true));
    edges.extend(top.into_iter().map(|[a, b]| [[a, t.y_top], [b, t.y_top]]));
    let bottom = uncovered([t.x_bottom_left, t.x_bottom_right], cover(t.below(), false));
    edges.extend(
        bottom
            .into_iter()
            .map(|[a, b]| [[a, t.y_bottom], [b, t.y_bottom]]),
    );
    edges
}

/// The parts of `span` no interval of `covers` covers; empty pieces dropped.
fn uncovered(span: [f32; 2], mut covers: Vec<[f32; 2]>) -> Vec<[f32; 2]> {
    covers.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]));
    let mut out = Vec::new();
    let mut at = span[0];
    for [from, to] in covers {
        if from > at {
            out.push([at, from.min(span[1])]);
        }
        at = at.max(to);
    }
    if at < span[1] {
        out.push([at, span[1]]);
    }
    out.retain(|[a, b]| b > a);
    out
}

/// The overlay of `planes`: bounds, bins and counts.
pub fn assemble(map: u32, planes: Vec<PlaneMesh>) -> PathingOverlay {
    let mut bounds: Option<[f32; 4]> = None;
    for v in planes.iter().flat_map(|p| &p.vertices) {
        let b = bounds.get_or_insert([v[0], v[1], v[0], v[1]]);
        *b = [
            b[0].min(v[0]),
            b[1].min(v[1]),
            b[2].max(v[0]),
            b[3].max(v[1]),
        ];
    }
    let side = |extent: f32| {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a finite non-negative count, capped"
        )]
        let n = if extent.is_finite() {
            ((extent / BIN_SIZE).floor() as usize).saturating_add(1)
        } else {
            1
        };
        n.clamp(1, MAX_BINS_SIDE)
    };
    let (columns, rows) = bounds.map_or((0, 0), |b| (side(b[2] - b[0]), side(b[3] - b[1])));
    let mut bins: Vec<Vec<TrapRange>> = vec![Vec::new(); columns.saturating_mul(rows)];
    if let Some([x0, y0, ..]) = bounds {
        for (p, mesh) in planes.iter().enumerate() {
            let plane = u32::try_from(p).unwrap_or(u32::MAX);
            for (k, corners) in mesh.vertices.as_chunks::<4>().0.iter().enumerate() {
                let first = u32::try_from(k).unwrap_or(u32::MAX);
                let lo = |axis: usize| {
                    corners
                        .iter()
                        .filter_map(|c| c.get(axis).copied())
                        .fold(f32::INFINITY, f32::min)
                };
                let hi = |axis: usize| {
                    corners
                        .iter()
                        .filter_map(|c| c.get(axis).copied())
                        .fold(f32::NEG_INFINITY, f32::max)
                };
                let span = |from: f32, to: f32, len: usize| {
                    Some((bin_index(from, len)?, bin_index(to, len)?))
                };
                let (Some((c0, c1)), Some((r0, r1))) = (
                    span(lo(0) - x0, hi(0) - x0, columns),
                    span(lo(1) - y0, hi(1) - y0, rows),
                ) else {
                    continue;
                };
                for row in r0..=r1 {
                    for column in c0..=c1 {
                        let Some(bin) = bins.get_mut(bin_at(row, column, columns)) else {
                            continue;
                        };
                        match bin.last_mut() {
                            Some(last)
                                if last.plane == plane
                                    && last.first.saturating_add(last.count) == first =>
                            {
                                last.count = last.count.saturating_add(1);
                            }
                            _ => bin.push(TrapRange {
                                plane,
                                first,
                                count: 1,
                            }),
                        }
                    }
                }
            }
        }
    }
    let stats = OverlayStats {
        planes: planes.len(),
        trapezoids: planes.iter().map(PlaneMesh::trapezoids).sum(),
        vertices: planes.iter().map(|p| p.vertices.len()).sum(),
        triangles: planes.iter().map(|p| p.indices.len().div_euclid(3)).sum(),
        edges: planes.iter().map(|p| p.outline.len()).sum(),
        ..OverlayStats::default()
    };
    let range = HeightRange::of(planes.iter().flat_map(|p| p.vertices.iter().map(|v| v[2])));
    PathingOverlay {
        map,
        planes,
        bounds,
        columns,
        rows,
        bins,
        stats,
        ground: None,
        range,
        tags: BTreeMap::new(),
    }
}

/// A background [`PathingOverlay::load`] and the handle to poll it.
#[derive(Debug)]
pub struct PathingOverlayBuild {
    map: u32,
    done: mpsc::Receiver<Result<PathingOverlay, &'static str>>,
}

impl PathingOverlayBuild {
    /// Starts building map `map`'s overlay on its own thread. Returns at once.
    #[must_use]
    pub fn start(source: Arc<dyn AssetSource>, map: u32) -> Self {
        let (send, done) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("pathing-overlay".to_owned())
            .spawn(move || {
                let built = PathingOverlay::load(source.as_ref(), map);
                if let Ok(overlay) = &built {
                    tracing::debug!(map, "{}", overlay.stats.line());
                }
                // The handle may be gone (a map change): nothing to tell.
                let _ = send.send(built);
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "pathing overlay: the worker would not start");
        }
        Self { map, done }
    }

    /// The map being built.
    #[must_use]
    pub const fn map(&self) -> u32 {
        self.map
    }

    /// The result once ready (once; drop the handle after), `None` while
    /// building.
    #[must_use]
    pub fn poll(&self) -> Option<Result<PathingOverlay, &'static str>> {
        match self.done.try_recv() {
            Ok(built) => Some(built),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err("the build stopped")),
        }
    }
}
