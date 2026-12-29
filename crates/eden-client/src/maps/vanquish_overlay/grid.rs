//! The Vanquish overlay's explore grid: GWToolbox's 83-unit cells over the map, walkable where a
//! reachable trapezoid touches, blocked where only an unreachable one does,
//! explored where a cell's centre has been within compass range of the player.
//!
//! | here | `VanquishMapOverlayWidget.cpp` (`upstream/dev` `9d5777f14`) |
//! |---|---|
//! | [`CELL`] = `Range::Adjacent / 2` | `:105` |
//! | [`ExploreGrid::build`]: bounds over **every** trapezoid (zero-height included) plus a cell, reachable ones walkable, the rest blocked; an empty reachable set makes every one walkable | `ComputeMapGrid` `:475-512`, `SnapshotPathingMap` `:457-471` |
//! | [`overlaps`] | `IsCellWalkableInTrapezoid` `:436-454` |
//! | [`ExploreGrid::sweep`]: no sweep under [`SWEEP_STEP`] of movement since the last, then every map cell whose centre is within 5000 | `UpdateExploration` `:186-230` |
//! | [`ExploreGrid::keep_explored`]: a rebuilt grid keeps the old one's explored map cells, and the next sweep is forced | `ApplyMapGrid` `:535-568` |
//! | [`ExploreGrid::frontier`]: an unexplored map cell's sides whose neighbour is explored | `ComputeCellFrontierEdges` `:358-384` |
//! | [`ExploreGrid::border`]: a walkable cell's sides whose neighbour is not walkable | `:514-527` |
//! | [`ExploreGrid::image`]: per cell, the inaccessible / blocked colour under the unexplored fog | `BuildStaticGeometryVertices` `:273-344`, `BuildFogVertices` `:232-256` (one texel per cell instead of quads, **OURS**) |
//! | [`RebuildGate`]: a rebuild when the player's trapezoid is not reachable, once per trapezoid | **OURS**: GWToolbox tests the player's cell every frame and rebuilds forever off-mesh (`:952-962`) |
//!
//! Source: rules transcribed from GWToolbox++
//! `Widgets/VanquishMapOverlayWidget.cpp`. The ranges are the client's
//! skill-table radii; GWCA names are labels only.

use std::collections::HashSet;

use eden_assets::map::Trapezoid;

use eden_pathing::{PathMap, TrapId};

#[cfg(test)]
mod tests;

/// A cell's side, world units: adjacent / 2 (the client's skill-table radius;
/// GWToolbox/GWCA's `Range::Adjacent` is 166, a
/// cell of 83).
pub const CELL: f32 = 78.0;
/// The movement that triggers a sweep: adjacent.
pub const SWEEP_STEP: f32 = 156.0;
/// The sweep's radius: `Range::Compass`.
pub const SWEEP_RANGE: f32 = super::COMPASS_RANGE;
/// The most cells along a side (a malformed huge map; the survey measures
/// retail).
pub const MAX_SIDE: usize = 4096;

/// A cell touched by a reachable trapezoid.
const WALKABLE: u8 = 1;
/// A cell touched only by unreachable ones.
const BLOCKED: u8 = 2;
/// A cell whose centre has been within [`SWEEP_RANGE`].
const EXPLORED: u8 = 4;

/// The image's colours, `0xAARRGGBB` (GWToolbox's settings and two fixed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridColours {
    /// `vq_color_inaccessible`, `(0, 0, 0, 190)`.
    pub inaccessible: u32,
    /// `vq_color_fog_unexplored`, `(0, 0, 0, 140)`.
    pub fog: u32,
    /// The fixed `vq_color_blocked`, `(60, 20, 20, 170)`.
    pub blocked: u32,
}

impl GridColours {
    /// GWToolbox's fixed `vq_color_blocked` (not a setting).
    pub const BLOCKED: u32 = 0xAA3C_1414;
}

impl Default for GridColours {
    fn default() -> Self {
        Self {
            inaccessible: 0xBE00_0000,
            fog: 0x8C00_0000,
            blocked: Self::BLOCKED,
        }
    }
}

/// The grid over one map load.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExploreGrid {
    /// The first cell's index on the world's 83-unit lattice.
    pub x0: i32,
    /// See [`Self::x0`].
    pub y0: i32,
    /// Cells along `x`.
    pub w: usize,
    /// Cells along `y`.
    pub h: usize,
    cells: Vec<u8>,
    last_check: Option<[f32; 2]>,
    force: bool,
}

/// Whether cell `(gx, gy)` (lattice indices) overlaps trapezoid `t`:
/// `IsCellWalkableInTrapezoid`.
#[must_use]
pub fn overlaps(gx: i32, gy: i32, t: &Trapezoid) -> bool {
    #[allow(clippy::cast_precision_loss, reason = "a lattice index")]
    let (cx0, cy0) = (gx as f32 * CELL, gy as f32 * CELL);
    let (cx1, cy1) = (cx0 + CELL, cy0 + CELL);
    if cy1 <= t.y_bottom || cy0 >= t.y_top {
        return false;
    }
    let y_lo = cy0.max(t.y_bottom);
    let y_hi = cy1.min(t.y_top);
    let height = t.y_top - t.y_bottom;
    if height < 0.001 {
        return cx1 > t.x_bottom_left.min(t.x_top_left)
            && cx0 < t.x_bottom_right.max(t.x_top_right);
    }
    let (t_lo, t_hi) = ((y_lo - t.y_bottom) / height, (y_hi - t.y_bottom) / height);
    let at = |bottom: f32, top: f32, s: f32| bottom + s * (top - bottom);
    let left = at(t.x_bottom_left, t.x_top_left, t_lo).min(at(t.x_bottom_left, t.x_top_left, t_hi));
    let right =
        at(t.x_bottom_right, t.x_top_right, t_lo).max(at(t.x_bottom_right, t.x_top_right, t_hi));
    cx1 > left && cx0 < right
}

/// `floor(v / CELL)` as a lattice index, saturated.
fn lattice(v: f32) -> i32 {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "saturating float to int cast"
    )]
    let i = (v / CELL).floor() as i32;
    i
}

impl ExploreGrid {
    /// The grid of `path`, walkable where a trapezoid of `reachable` touches
    /// (every trapezoid when `reachable` is empty), blocked where only others
    /// do.
    #[must_use]
    pub fn build(path: &PathMap, reachable: &HashSet<TrapId>) -> Self {
        let traps: Vec<(TrapId, &Trapezoid)> = (0..)
            .map_while(|p| path.plane(p).map(|plane| (p, plane)))
            .flat_map(|(p, plane)| {
                (0..plane.trapezoids.len()).filter_map(move |i| {
                    let id = path.trap_id(p, u32::try_from(i).ok()?)?;
                    Some((id, plane.trapezoids.get(i)?))
                })
            })
            .collect();
        let mut lo = [f32::INFINITY; 2];
        let mut hi = [f32::NEG_INFINITY; 2];
        for (_, t) in &traps {
            lo[0] = lo[0].min(t.x_top_left.min(t.x_bottom_left));
            hi[0] = hi[0].max(t.x_top_right.max(t.x_bottom_right));
            lo[1] = lo[1].min(t.y_bottom);
            hi[1] = hi[1].max(t.y_top);
        }
        if !(lo[0].is_finite() && lo[1].is_finite() && hi[0].is_finite() && hi[1].is_finite()) {
            return Self::default();
        }
        let x0 = lattice(lo[0]).saturating_sub(1);
        let y0 = lattice(lo[1]).saturating_sub(1);
        let side = |from: i32, to: f32| {
            #[allow(
                clippy::cast_possible_truncation,
                reason = "saturating float to int cast"
            )]
            let end = (to / CELL).ceil() as i32;
            usize::try_from(end.saturating_add(1).saturating_sub(from))
                .unwrap_or(0)
                .min(MAX_SIDE)
        };
        let (w, h) = (side(x0, hi[0]), side(y0, hi[1]));
        let mut grid = Self {
            x0,
            y0,
            w,
            h,
            cells: vec![0; w.saturating_mul(h)],
            last_check: None,
            force: false,
        };
        for (id, t) in traps {
            let bit = if reachable.is_empty() || reachable.contains(&id) {
                WALKABLE
            } else {
                BLOCKED
            };
            let gy0 = lattice(t.y_bottom);
            #[allow(
                clippy::cast_possible_truncation,
                reason = "saturating float to int cast"
            )]
            let gy1 = (t.y_top / CELL).ceil() as i32;
            let gx0 = lattice(t.x_top_left.min(t.x_bottom_left));
            #[allow(
                clippy::cast_possible_truncation,
                reason = "saturating float to int cast"
            )]
            let gx1 = (t.x_top_right.max(t.x_bottom_right) / CELL).ceil() as i32;
            // Only the grid's own cells: a huge finite coordinate (a malformed
            // map) saturates the span to the whole `i32` range.
            let last = |from: i32, n: usize| {
                from.saturating_add(i32::try_from(n).unwrap_or(i32::MAX))
                    .saturating_sub(1)
            };
            let (gx0, gx1) = (gx0.max(grid.x0), gx1.min(last(grid.x0, grid.w)));
            let (gy0, gy1) = (gy0.max(grid.y0), gy1.min(last(grid.y0, grid.h)));
            for gy in gy0..=gy1 {
                for gx in gx0..=gx1 {
                    let Some(i) = grid.index(gx, gy) else {
                        continue;
                    };
                    if grid.cells.get(i).is_some_and(|c| c & bit == 0)
                        && overlaps(gx, gy, t)
                        && let Some(c) = grid.cells.get_mut(i)
                    {
                        *c |= bit;
                    }
                }
            }
        }
        grid
    }

    /// Cell `(gx, gy)`'s index, `None` outside.
    #[must_use]
    pub fn index(&self, gx: i32, gy: i32) -> Option<usize> {
        let lx = usize::try_from(gx.checked_sub(self.x0)?).ok()?;
        let ly = usize::try_from(gy.checked_sub(self.y0)?).ok()?;
        (lx < self.w && ly < self.h).then(|| ly.saturating_mul(self.w).saturating_add(lx))
    }

    fn bits(&self, gx: i32, gy: i32) -> u8 {
        self.index(gx, gy)
            .and_then(|i| self.cells.get(i))
            .copied()
            .unwrap_or(0)
    }

    /// Walkable (touched by a reachable trapezoid).
    #[must_use]
    pub fn walkable(&self, gx: i32, gy: i32) -> bool {
        self.bits(gx, gy) & WALKABLE != 0
    }

    /// A map cell (walkable or blocked): what the fog covers.
    #[must_use]
    pub fn map_cell(&self, gx: i32, gy: i32) -> bool {
        self.bits(gx, gy) & (WALKABLE | BLOCKED) != 0
    }

    /// Explored.
    #[must_use]
    pub fn explored(&self, gx: i32, gy: i32) -> bool {
        self.bits(gx, gy) & EXPLORED != 0
    }

    /// The sweep at the player's `at`: nothing when the last sweep was under
    /// [`SWEEP_STEP`] away (unless forced); else every map cell whose centre
    /// lies within [`SWEEP_RANGE`] is explored. Returns the newly explored
    /// cells' lattice indices.
    pub fn sweep(&mut self, at: [f32; 2]) -> Vec<(i32, i32)> {
        if let Some(last) = self.last_check
            && !self.force
            && distance_sq(last, at) < SWEEP_STEP * SWEEP_STEP
        {
            return Vec::new();
        }
        self.force = false;
        self.last_check = Some(at);
        #[allow(clippy::cast_possible_truncation, reason = "a small constant ratio")]
        let reach = ((SWEEP_RANGE / CELL) as i32).saturating_add(1);
        let (px, py) = (lattice(at[0]), lattice(at[1]));
        let mut new = Vec::new();
        for gy in py.saturating_sub(reach)..=py.saturating_add(reach) {
            for gx in px.saturating_sub(reach)..=px.saturating_add(reach) {
                #[allow(clippy::cast_precision_loss, reason = "a lattice index")]
                let centre = [(gx as f32 + 0.5) * CELL, (gy as f32 + 0.5) * CELL];
                if distance_sq(centre, at) > SWEEP_RANGE * SWEEP_RANGE {
                    continue;
                }
                let Some(i) = self.index(gx, gy) else {
                    continue;
                };
                if let Some(c) = self.cells.get_mut(i)
                    && *c & EXPLORED == 0
                    && *c & (WALKABLE | BLOCKED) != 0
                {
                    *c |= EXPLORED;
                    new.push((gx, gy));
                }
            }
        }
        new
    }

    /// `self` rebuilt from `old`: `old`'s explored cells that are map cells
    /// here stay explored; the next sweep is forced.
    pub fn keep_explored(&mut self, old: &Self) {
        for ly in 0..old.h {
            for lx in 0..old.w {
                let (Ok(dx), Ok(dy)) = (i32::try_from(lx), i32::try_from(ly)) else {
                    continue;
                };
                let (gx, gy) = (old.x0.saturating_add(dx), old.y0.saturating_add(dy));
                if !old.explored(gx, gy) || !self.map_cell(gx, gy) {
                    continue;
                }
                if let Some(c) = self.index(gx, gy).and_then(|i| self.cells.get_mut(i)) {
                    *c |= EXPLORED;
                }
            }
        }
        self.last_check = old.last_check;
        self.force = true;
    }

    /// The cell sides where `keep(cell)` and `!keep(neighbour)` per
    /// `outside`, world units.
    fn sides(
        &self,
        keep: impl Fn(i32, i32) -> bool,
        outside: impl Fn(i32, i32) -> bool,
    ) -> Vec<[[f32; 2]; 2]> {
        let mut out = Vec::new();
        for ly in 0..self.h {
            for lx in 0..self.w {
                let (Ok(dx), Ok(dy)) = (i32::try_from(lx), i32::try_from(ly)) else {
                    continue;
                };
                let (gx, gy) = (self.x0.saturating_add(dx), self.y0.saturating_add(dy));
                if !keep(gx, gy) {
                    continue;
                }
                #[allow(clippy::cast_precision_loss, reason = "a lattice index")]
                let (x0, y0) = (gx as f32 * CELL, gy as f32 * CELL);
                let (x1, y1) = (x0 + CELL, y0 + CELL);
                if outside(gx, gy.saturating_sub(1)) {
                    out.push([[x0, y0], [x1, y0]]);
                }
                if outside(gx, gy.saturating_add(1)) {
                    out.push([[x0, y1], [x1, y1]]);
                }
                if outside(gx.saturating_sub(1), gy) {
                    out.push([[x0, y0], [x0, y1]]);
                }
                if outside(gx.saturating_add(1), gy) {
                    out.push([[x1, y0], [x1, y1]]);
                }
            }
        }
        out
    }

    /// The frontier: each side of an unexplored map cell whose neighbour is
    /// explored, world units.
    #[must_use]
    pub fn frontier(&self) -> Vec<[[f32; 2]; 2]> {
        self.sides(
            |gx, gy| self.map_cell(gx, gy) && !self.explored(gx, gy),
            |gx, gy| self.explored(gx, gy),
        )
    }

    /// The walkable region's border, world units.
    #[must_use]
    pub fn border(&self) -> Vec<[[f32; 2]; 2]> {
        self.sides(
            |gx, gy| self.walkable(gx, gy),
            |gx, gy| !self.walkable(gx, gy),
        )
    }

    /// The image: `([w, h], rgba)`, one texel per cell (`texel_of`), row 0
    /// the smallest `y`.
    #[must_use]
    pub fn image(&self, colours: GridColours) -> ([u32; 2], Vec<u8>) {
        let mut out = Vec::with_capacity(self.cells.len().saturating_mul(4));
        for &c in &self.cells {
            out.extend(texel_of(c, colours));
        }
        let side = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        ([side(self.w), side(self.h)], out)
    }

    /// Writes cells `changed`' texels into `image` (as [`Self::image`] made
    /// it) and returns their bounding rectangle `[x, y, w, h]` in texels:
    /// what a sweep changed, for a patch upload instead of a new image.
    pub fn update_image(
        &self,
        image: &mut [u8],
        changed: &[(i32, i32)],
        colours: GridColours,
    ) -> Option<[u32; 4]> {
        let mut lo = [usize::MAX; 2];
        let mut hi = [0_usize; 2];
        for &(gx, gy) in changed {
            let Some(i) = self.index(gx, gy) else {
                continue;
            };
            let Some(&c) = self.cells.get(i) else {
                continue;
            };
            let at = i.saturating_mul(4);
            if let Some(t) = image.get_mut(at..at.saturating_add(4)) {
                t.copy_from_slice(&texel_of(c, colours));
            }
            let (lx, ly) = (i.rem_euclid(self.w.max(1)), i.div_euclid(self.w.max(1)));
            lo = [lo[0].min(lx), lo[1].min(ly)];
            hi = [hi[0].max(lx), hi[1].max(ly)];
        }
        if lo[0] > hi[0] {
            return None;
        }
        let u = |n: usize| u32::try_from(n).ok();
        Some([
            u(lo[0])?,
            u(lo[1])?,
            u(hi[0].saturating_sub(lo[0]).saturating_add(1))?,
            u(hi[1].saturating_sub(lo[1]).saturating_add(1))?,
        ])
    }

    /// World `p` in the image's `0..1` coordinates.
    #[must_use]
    pub fn uv(&self, p: [f32; 2]) -> [f32; 2] {
        #[allow(clippy::cast_precision_loss, reason = "at most MAX_SIDE cells")]
        let (ox, oy, sx, sy) = (
            self.x0 as f32 * CELL,
            self.y0 as f32 * CELL,
            self.w.max(1) as f32 * CELL,
            self.h.max(1) as f32 * CELL,
        );
        [(p[0] - ox) / sx, (p[1] - oy) / sy]
    }
}

/// One cell's texel: a walkable cell clear, a blocked one `colours.blocked`,
/// any other `colours.inaccessible`; an unexplored map cell's fog over that.
#[allow(
    clippy::many_single_char_names,
    reason = "a cell and its a, r, g, b channels"
)]
fn texel_of(c: u8, colours: GridColours) -> [u8; 4] {
    let rgba = |argb: u32| {
        let [a, r, g, b] = argb.to_be_bytes();
        [r, g, b, a]
    };
    let base = if c & WALKABLE != 0 {
        [0; 4]
    } else if c & BLOCKED != 0 {
        rgba(colours.blocked)
    } else {
        rgba(colours.inaccessible)
    };
    if c & (WALKABLE | BLOCKED) != 0 && c & EXPLORED == 0 {
        over(rgba(colours.fog), base)
    } else {
        base
    }
}

/// Straight `src` over `dst` (both straight RGBA).
fn over(src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    let (sa, da) = (f32::from(src[3]) / 255.0, f32::from(dst[3]) / 255.0);
    let a = sa + da * (1.0 - sa);
    if a <= 0.0 {
        return [0; 4];
    }
    let mix = |s: u8, d: u8| {
        let v = (f32::from(s) * sa + f32::from(d) * da * (1.0 - sa)) / a;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "0..=255"
        )]
        let b = v.round().clamp(0.0, 255.0) as u8;
        b
    };
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "0..=255"
    )]
    let alpha = (a * 255.0).round().clamp(0.0, 255.0) as u8;
    [
        mix(src[0], dst[0]),
        mix(src[1], dst[1]),
        mix(src[2], dst[2]),
        alpha,
    ]
}

/// A rebuild when the player stands on a trapezoid outside the reachable
/// set - once per trapezoid, so an off-mesh player cannot loop it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RebuildGate {
    asked: Option<TrapId>,
}

impl RebuildGate {
    /// Whether to rebuild now: the player's trapezoid `on` is known, not in
    /// `reachable`, and not the one a rebuild was already asked for.
    pub fn check(&mut self, on: Option<TrapId>, reachable: &HashSet<TrapId>) -> bool {
        let Some(on) = on else {
            return false;
        };
        if reachable.contains(&on) || self.asked == Some(on) {
            return false;
        }
        self.asked = Some(on);
        true
    }
}

/// The squared distance from `a` to `b`.
fn distance_sq(a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
    dx * dx + dy * dy
}

/// What a grid build starts from: the map's path, the player's position and
/// plane for the walk's seed (`None`: no player, every trapezoid walkable),
/// the map's gates and the live closed planes.
#[derive(Clone, Debug)]
pub struct GridInputs {
    /// The map's path (shared with the planner / navmesh, not a copy).
    pub path: std::sync::Arc<PathMap>,
    /// The player's `x, y` and plane.
    pub player: Option<([f32; 2], u32)>,
    /// The map's travel gates (`maps::cartography::bake::MapGround::gates`).
    pub gates: Vec<crate::maps::cartography::bake::Gate>,
    /// The closed planes.
    pub blocked: eden_pathing::BlockedPlanes,
}

/// The walk GWToolbox's grid rasterises: from the player's trapezoid
/// (its plane first, else the first plane holding it), gates the player
/// stands in dropped, closed planes not entered; empty without a seed.
#[must_use]
pub fn reachable_from(inputs: &GridInputs) -> HashSet<TrapId> {
    let path = &inputs.path;
    let Some(([x, y], plane)) = inputs.player else {
        return HashSet::new();
    };
    let seed = eden_pathing::find_trapezoid(path, x, y, plane).or_else(|| {
        (0..)
            .map_while(|p| path.plane(p).map(|_| p))
            .find_map(|p| eden_pathing::find_trapezoid(path, x, y, p))
    });
    let Some(seed) = seed else {
        return HashSet::new();
    };
    let gates = crate::maps::cartography::bake::gates_outside(&inputs.gates, [x, y]);
    crate::maps::cartography::bake::reachable_open(path, &[seed], &gates, &inputs.blocked)
}

/// A finished build: the grid, the walk it was rasterised from, the path
/// (kept for the player's trapezoid and rebuilds) and the map's prop tag table
/// (for the closed planes).
#[derive(Debug)]
pub struct BuiltGrid {
    /// The grid.
    pub grid: ExploreGrid,
    /// The reachable trapezoids.
    pub reachable: HashSet<TrapId>,
    /// The map's path.
    pub path: std::sync::Arc<PathMap>,
    /// The map's gates.
    pub gates: Vec<crate::maps::cartography::bake::Gate>,
    /// The map's prop tag table.
    pub tags: std::collections::BTreeMap<u16, u16>,
}

/// A grid built on its own thread (on the map load, the mission map open
/// or not: **OURS**, GWToolbox builds only while it is render-ready).
#[derive(Debug)]
pub struct ExploreGridBuild {
    done: std::sync::mpsc::Receiver<BuiltGrid>,
}

impl ExploreGridBuild {
    /// Starts the walk and the grid over `inputs`. Returns at once.
    #[must_use]
    pub fn start(inputs: GridInputs, tags: std::collections::BTreeMap<u16, u16>) -> Self {
        Self::spawn(move || Some((inputs, tags)))
    }

    /// Reads map `file`'s ground (its path and gates) and prop tags from
    /// `source`, closes the planes `states` (`StoC 273`'s bits by tag) shut,
    /// then builds as [`Self::start`]. Returns at once.
    #[must_use]
    pub fn load(
        source: std::sync::Arc<dyn eden_store::AssetSource>,
        file: u32,
        player: Option<([f32; 2], u32)>,
        states: std::collections::BTreeMap<u16, u32>,
    ) -> Self {
        Self::spawn(move || {
            let ground = crate::maps::cartography::bake::ground_of(source.as_ref(), file)?;
            let tags = crate::map_content::geometry::props_table_and_tags(source.as_ref(), file)
                .map_or_else(
                    |_| std::collections::BTreeMap::default(),
                    |(_, _, tags)| eden_pathing::blocked::tag_table(tags),
                );
            let blocked = eden_pathing::blocked::blocked_planes(&ground.path, &tags, &states);
            Some((
                GridInputs {
                    path: std::sync::Arc::new(ground.path),
                    player,
                    gates: ground.gates,
                    blocked,
                },
                tags,
            ))
        })
    }

    fn spawn(
        make: impl FnOnce() -> Option<(GridInputs, std::collections::BTreeMap<u16, u16>)>
        + Send
        + 'static,
    ) -> Self {
        let (send, done) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("vanquish-grid".to_owned())
            .spawn(move || {
                let Some((inputs, tags)) = make() else {
                    return;
                };
                let reachable = reachable_from(&inputs);
                let grid = ExploreGrid::build(&inputs.path, &reachable);
                // The handle may be gone (a map change): nothing to tell.
                let _ = send.send(BuiltGrid {
                    grid,
                    reachable,
                    path: inputs.path,
                    gates: inputs.gates,
                    tags,
                });
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "vanquish overlay: the grid worker would not start");
        }
        Self { done }
    }

    /// The build once finished (once), `None` while building or after a
    /// failed read.
    #[must_use]
    pub fn poll(&self) -> Option<BuiltGrid> {
        self.done.try_recv().ok()
    }
}
