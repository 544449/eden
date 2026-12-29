//! The client's terrain horizon cull. Every frame the update sweeps rays from the camera eye across
//! a 400 x 400 grid of 192-unit terrain min/max cells and keeps two bit planes: cells visible over
//! the terrain, and cells seen after the sight line dropped under the sea (the water reflection's
//! set). Props draw only from partition cells whose bit is set; the reflection is skipped when no
//! cell is reflection-visible.
//!
//! Eden's planes leave out the per-row frustum AND, because Eden frustum-culls each drawn part
//! itself. The working sets ([`MapVis::working_cells`]: agents, props) apply it, from the view's
//! footprint, since what they keep is what the client animates.
//!
//! Heights are the game's: z is down, so a cell's `min` is its HIGHER point.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::indexing_slicing,
    clippy::many_single_char_names,
    clippy::integer_division,
    reason = "grid coordinates are bounded by GRID (400) and map tiles (< 2^16); the \
              float-to-tile conversions are floors of clamped, finite values; [x, y] \
              pairs are indexed by axis 0..2 and the plane arrays by VisType (0..2); \
              c, d, x, y are short coordinate names; a flat cell index splits into row and column"
)]

use crate::map_content::geometry::{MapTerrain, VIS_CELL_SAMPLES};

/// World units per terrain tile.
const TILE: f32 = 96.0;
/// Tiles per block.
const BLOCK_TILES: i32 = 32;
/// Sub-cells per block side: one vis cell is 2 x 2 tiles.
const BLOCK_CELLS: usize = 16;
/// Tiles per vis cell side.
const CELL_TILES: i32 = 2;
/// Vis cells per grid side: 25 blocks.
pub const GRID: usize = 400;
/// The last grid index; also the clamp the ray cast applies to a sampled cell.
const GRID_LAST: i32 = 399;
/// Blocks the window starts before the eye's block.
const WINDOW_BLOCKS_BEFORE: i32 = 12;
/// The window's side in tiles.
const WINDOW_TILES: i32 = 800;
/// Mip levels: 400, 200, 100, 50 and 25 cells per side.
pub const LEVELS: usize = 5;
/// The level the props partition queries: 1536-unit cells.
pub const PROP_LEVEL: usize = 3;
/// The level the agent partition queries: 768-unit cells.
pub const AGENT_LEVEL: usize = 2;
/// The agent partition's cull radius in [`AGENT_LEVEL`] cells
/// (`ceil(5000 / 768)`).
pub const AGENT_CULL_CELLS: i32 = 7;
/// The props' view-distance cap at distance multiplier 1; the client takes `min
/// (multiplier × 21504, 36864)` ([`prop_view_cap`]).
pub const PROP_VIEW_CAP: f32 = 21504.0;
/// The ceiling on [`prop_view_cap`].
pub const PROP_VIEW_CAP_MAX: f32 = 36864.0;

/// The props' view-distance cap under the props distance `multiplier` (2 under
/// maximum detail, 1 without: [`crate::map_content::detail`]).
#[must_use]
pub fn prop_view_cap(multiplier: u8) -> f32 {
    (f32::from(multiplier.max(1)) * PROP_VIEW_CAP).min(PROP_VIEW_CAP_MAX)
}

/// The props partition's cull radius in [`PROP_LEVEL`] cells for this
/// frame's fog (`ceil(min(view distance, cap) / cell size)`). `fog` is the
/// zone-blended `HazeRecord::fog_params` with the detail multiplier
/// ([`crate::map_content::detail::haze_multiplier`], read now) on its end, so
/// the end is `-y / x`; the view distance is the environment's view distance:
/// the raw end times the multiplier, plus `0.5` when it is over 1. A record
/// with no depth haze (`x = 0`) has no finite end: the cap ([`prop_view_cap`]
/// under the props distance multiplier). Assumed: the environment's end is the
/// blended record's unscaled end.
#[must_use]
pub fn prop_cull_cells(fog: [f32; 4]) -> i32 {
    use crate::map_content::detail::{
        haze_multiplier_for, max_detail, props_distance_multiplier_for,
    };
    let detail = max_detail();
    prop_cull_cells_with(
        fog,
        haze_multiplier_for(detail),
        prop_view_cap(props_distance_multiplier_for(detail)),
    )
}

/// [`prop_cull_cells`] under the haze `multiplier` and the props view `cap`.
#[must_use]
pub fn prop_cull_cells_with(fog: [f32; 4], multiplier: f32, cap: f32) -> i32 {
    let end = -fog[1] / fog[0] / multiplier;
    let view = if end.is_finite() && end > 0.0 {
        end * if multiplier > 1.0 {
            multiplier + 0.5
        } else {
            multiplier
        }
    } else {
        cap
    };
    let cell = TILE * (CELL_TILES << PROP_LEVEL) as f32;
    ((1.0 / cell) * view.min(cap)).ceil() as i32
}
/// The sweep's eye sits this far above the camera (`eye.z - 50`).
const EYE_LIFT: f32 = 50.0;
/// A first ray that stops within this many steps gets its twin.
///
const SHORT_RAY_STEPS: f32 = 10.0;
/// `global_min - 1`: the stop threshold's margin over the highest cell.
const STOP_MARGIN: f32 = 1.0;
/// Major-axis steps a ray may take; the `-INF` ring stops every finite ray
/// sooner. Only a non-finite eye would reach it.
const MAX_RAY_STEPS: u32 = 2 * GRID as u32;

/// One vis cell's height range: `min` is the higher point (z is down) less
/// the max agent height, `max` the lower point.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Range {
    min: f32,
    max: f32,
}

/// Off the map: an infinitely tall wall.
const OFF_MAP: Range = Range {
    min: f32::MIN,
    max: f32::MIN,
};
/// The grid's outer ring.
const RING: Range = Range {
    min: f32::NEG_INFINITY,
    max: f32::NEG_INFINITY,
};

/// One block's 16 x 16 cells plus its lowest `min`.
#[derive(Clone, Debug)]
struct Block {
    cells: [Range; BLOCK_CELLS * BLOCK_CELLS],
    min: f32,
}

/// Which of the two planes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisType {
    /// `0`: seen over the terrain.
    Normal = 0,
    /// `1`: seen after the sight line went under the sea.
    Reflected = 1,
}

/// What one [`MapVis::update`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VisUpdate {
    /// The planes changed.
    pub dirty: bool,
    /// Some cell is reflection-visible. Eden counts cells outside the view
    /// too.
    pub any_reflected: bool,
}

/// A prop's visibility in the two planes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PropVis {
    /// In the normal draw list.
    pub normal: bool,
    /// In the reflected draw list.
    pub reflected: bool,
}

impl PropVis {
    /// Before the first sweep, every cell is set.
    pub const ALL: Self = Self {
        normal: true,
        reflected: true,
    };
}

/// One partition's cells kept this frame ([`MapVis::working_cells`]), in [`PropCells`]' coordinates
/// at its level.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkingCells {
    /// First cell of the cull window, `[column, row]`.
    min: [i32; 2],
    /// One past its last.
    max: [i32; 2],
    /// Row-major over the window.
    kept: Vec<bool>,
}

impl WorkingCells {
    /// Whether an object binned in `cells` is in the working set: one of its cells is in the window
    /// and kept.
    #[must_use]
    pub fn holds(&self, cells: PropCells) -> bool {
        let width = self.max[0] - self.min[0];
        let lo = [0, 1].map(|axis| cells.min[axis].max(self.min[axis]));
        let hi = [0, 1].map(|axis| cells.max[axis].min(self.max[axis]));
        (lo[1]..hi[1]).any(|row| {
            (lo[0]..hi[0]).any(|column| {
                let at = (row - self.min[1]) * width + (column - self.min[0]);
                self.kept.get(at as usize) == Some(&true)
            })
        })
    }
}

/// A prop's partition cells ([`MapVis::prop_cells`]): `[min, max)` per axis,
/// [`PROP_LEVEL`] cells from the map rect's top-left, y down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PropCells {
    /// First cell, `[column, row]`.
    pub min: [i32; 2],
    /// One past the last cell.
    pub max: [i32; 2],
}

/// The [`PROP_LEVEL`] planes ([`MapVis::prop_planes`]): `side × side` cells,
/// row-major, the first at `origin` in [`PropCells`]' coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PropPlanes {
    /// The window's first cell, `[column, row]`.
    pub origin: [i32; 2],
    /// Cells per side (50).
    pub side: usize,
    /// [`VisType::Normal`]: the main draw list.
    pub normal: Vec<bool>,
    /// [`VisType::Reflected`]: the water reflection's list.
    pub reflected: Vec<bool>,
}

/// One level's planes as plane words ([`MapVis::level_planes`]): `side`
/// rows of `words` words, bit `column & 31` of word `column >> 5`; cell
/// `[0, 0]` is `origin` in [`MapVis::cell`]'s coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LevelPlanes {
    /// The level (`0` = 192-unit cells, each level doubles).
    pub level: usize,
    /// The window's first cell, `[column, row]`.
    pub origin: [i32; 2],
    /// Cells per side (`400 >> level`).
    pub side: usize,
    /// Words per row.
    pub words: usize,
    /// [`VisType::Normal`]: the main draw list.
    pub normal: Vec<u32>,
    /// [`VisType::Reflected`]: the water reflection's list.
    pub reflected: Vec<u32>,
}

/// What the horizon cull reads from the map: the bordered terrain heights
/// ([`MapTerrain::heights`]), the grid origin (the map rect's top-left), the `VisData` floors and
/// the max agent height.
#[derive(Clone, Copy, Debug)]
pub struct VisTerrain<'a> {
    /// Row-major, `columns * rows`.
    pub heights: &'a [f32],
    /// Vertex columns: tiles across + 1.
    pub columns: u32,
    /// Vertex rows: tiles down + 1.
    pub rows: u32,
    /// World `(min x, max y)` of vertex `(0, 0)`.
    pub origin: [f32; 2],
    /// [`MapTerrain::vis_floors`].
    pub floors: &'a [[f32; VIS_CELL_SAMPLES]],
    /// [`MapTerrain::max_agent_height`].
    pub max_agent_height: f32,
}

impl<'a> VisTerrain<'a> {
    /// The map's own inputs.
    #[must_use]
    pub fn of(terrain: &'a MapTerrain) -> Self {
        let origin = terrain.origin();
        Self {
            heights: terrain.heights(),
            columns: terrain.columns(),
            rows: terrain.rows(),
            origin: [origin[0], origin[1]],
            floors: terrain.vis_floors(),
            max_agent_height: terrain.max_agent_height(),
        }
    }
}

/// The map's horizon cull state.
#[derive(Clone, Debug)]
pub struct MapVis {
    /// Map rect left edge and top edge (terrain grid origin).
    min_x: f32,
    max_y: f32,
    /// Map size in tiles.
    tiles: [i32; 2],
    /// Blocks across.
    blocks_x: usize,
    /// Every block, built once.
    blocks: Vec<Block>,
    /// `[row * GRID + column]`.
    grid: Vec<Range>,
    /// The window origin in tiles, `None` before the first update.
    window: Option<[i32; 2]>,
    global_min: f32,
    eye_cell: [i32; 2],
    /// `eye.z - 50` of the last sweep; `+INF` forces one.
    eye_z: f32,
    sea: f32,
    /// `[type][level]`, rows of `words(level)` words.
    planes: [[Vec<u32>; LEVELS]; 2],
    swept: bool,
    /// Bumped whenever [`MapVis::update`] changes the planes or the window
    /// (the key of [`MapVis::working_cells`]' cache).
    generation: u64,
    /// The last [`MapVis::working_cells`] answers.
    cells: CellsCache,
}

/// [`MapVis::working_cells`]' inputs that decide its answer: the planes'
/// generation, the partition level and radius, the eye's cell and the view.
#[derive(Clone, Debug, PartialEq)]
struct CellsKey {
    generation: u64,
    level: usize,
    radius: i32,
    at: [i32; 2],
    view: Option<crate::props::effects::Footprint>,
}

/// The last answers of [`MapVis::working_cells`], one per `(level, radius)`
/// asked (the props' and the agents'). A clone starts empty.
#[derive(Debug, Default)]
struct CellsCache(std::sync::Mutex<Vec<(CellsKey, WorkingCells)>>);

/// At most this many `(level, radius)` answers are kept.
const CELLS_CACHED: usize = 4;

impl Clone for CellsCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl CellsCache {
    fn get(&self, key: &CellsKey) -> Option<WorkingCells> {
        let cached = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        cached
            .iter()
            .find(|(at, _)| at == key)
            .map(|(_, cells)| cells.clone())
    }

    fn put(&self, key: CellsKey, cells: &WorkingCells) {
        let mut cached = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        cached.retain(|(at, _)| (at.level, at.radius) != (key.level, key.radius));
        if cached.len() >= CELLS_CACHED {
            cached.remove(0);
        }
        cached.push((key, cells.clone()));
    }
}

/// Words per plane row at `level`.
const fn words(level: usize) -> usize {
    (GRID >> level).div_ceil(32)
}

impl MapVis {
    /// Builds the min/max pyramid for `terrain`.
    #[must_use]
    pub fn new(terrain: VisTerrain<'_>) -> Self {
        let tiles = [
            terrain.columns.saturating_sub(1) as i32,
            terrain.rows.saturating_sub(1) as i32,
        ];
        let blocks_x = ceil_div(tiles[0], BLOCK_TILES).max(0) as usize;
        let blocks_y = ceil_div(tiles[1], BLOCK_TILES).max(0) as usize;
        let mut blocks = Vec::with_capacity(blocks_x * blocks_y);
        for by in 0..blocks_y {
            for bx in 0..blocks_x {
                let floor = terrain.floors.get(by * blocks_x + bx);
                blocks.push(build_block(&terrain, [bx, by], floor));
            }
        }
        Self {
            min_x: terrain.origin[0],
            max_y: terrain.origin[1],
            tiles,
            blocks_x,
            blocks,
            grid: vec![OFF_MAP; GRID * GRID],
            window: None,
            global_min: f32::INFINITY,
            eye_cell: [0, 0],
            eye_z: f32::INFINITY,
            sea: f32::NAN,
            planes: std::array::from_fn(|_| {
                std::array::from_fn(|level| vec![0; words(level) * (GRID >> level)])
            }),
            swept: false,
            generation: 0,
            cells: CellsCache::default(),
        }
    }

    /// One frame's update: `eye` is the camera eye, `sea` the sea's world z (the negated sea
    /// level). A non-finite eye leaves the planes as they are.
    pub fn update(&mut self, eye: [f32; 3], sea: f32) -> VisUpdate {
        if !eye
            .iter()
            .chain(&[self.min_x, self.max_y])
            .all(|v| v.is_finite())
        {
            return VisUpdate {
                dirty: false,
                any_reflected: self.any_reflected(),
            };
        }
        let max_x = self.min_x + self.tiles[0] as f32 * TILE;
        let min_y = self.max_y - self.tiles[1] as f32 * TILE;
        let x = eye[0].clamp(self.min_x, max_x.max(self.min_x));
        let y = eye[1].clamp(min_y.min(self.max_y), self.max_y);
        let tile = [
            ((x - self.min_x) / TILE).floor() as i32,
            ((self.max_y - y) / TILE).floor() as i32,
        ];
        let window = tile.map(|t| (t.div_euclid(BLOCK_TILES) - WINDOW_BLOCKS_BEFORE) * BLOCK_TILES);
        let mut dirty = false;
        // The first call since the map loaded.
        if self.window != Some(window) || self.global_min.to_bits() == f32::INFINITY.to_bits() {
            self.window = Some(window);
            self.fill_grid(window);
            self.eye_z = f32::INFINITY;
            dirty = true;
        }
        let cell = [0, 1].map(|axis| {
            (tile[axis] - window[axis])
                .div_euclid(CELL_TILES)
                .clamp(1, GRID_LAST - 1)
        });
        // The eye rose more than 50 since the last sweep.
        if cell != self.eye_cell || eye[2] < self.eye_z || sea.to_bits() != self.sea.to_bits() {
            self.eye_cell = cell;
            self.eye_z = eye[2] - EYE_LIFT;
            self.sea = sea;
            self.sweep();
            self.build_mips();
            self.swept = true;
            dirty = true;
        }
        if dirty {
            self.generation = self.generation.wrapping_add(1);
        }
        VisUpdate {
            dirty,
            any_reflected: self.any_reflected(),
        }
    }

    /// Any reflection-visible cell.
    #[must_use]
    pub fn any_reflected(&self) -> bool {
        !self.swept || self.planes[1][0].iter().any(|&word| word != 0)
    }

    /// Reflection visibility within the view: whether a reflection-visible level-0 cell lies under
    /// the view's ground footprint, `footprint` being world `(x, y)` points (the eye and the far
    /// plane's corners) whose convex hull is that footprint. Each grid row takes the hull's
    /// `[floor(x0), ceil(x1))` cell span over the row's band; a row's bits outside it are ignored.
    /// `true` before the first sweep (all cells visible) or without a footprint. The water draws no
    /// reflection while it is `false`.
    #[must_use]
    pub fn any_reflected_in(&self, footprint: &[[f32; 2]]) -> bool {
        let Some(window) = self.window.filter(|_| self.swept) else {
            return true;
        };
        let size = TILE * CELL_TILES as f32;
        let cells: Vec<[f32; 2]> = footprint
            .iter()
            .map(|p| {
                [
                    (p[0] - self.min_x) / size - window[0].div_euclid(CELL_TILES) as f32,
                    (self.max_y - p[1]) / size - window[1].div_euclid(CELL_TILES) as f32,
                ]
            })
            .collect();
        if cells.is_empty() || !cells.iter().flatten().all(|v| v.is_finite()) {
            return true;
        }
        let hull = convex_hull(cells);
        let (lo, hi) = hull
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
                (lo.min(p[1]), hi.max(p[1]))
            });
        let rows = (lo.floor().max(0.0) as i32)..(hi.ceil().min(GRID as f32) as i32);
        rows.into_iter().any(|row| {
            let Some((x0, x1)) = band_span(&hull, row as f32, row as f32 + 1.0) else {
                return false;
            };
            let columns = (x0.floor().max(0.0) as i32)..(x1.ceil().min(GRID as f32) as i32);
            columns
                .into_iter()
                .any(|column| self.bit(VisType::Reflected, 0, [column, row]) == Some(true))
        })
    }

    /// One plane bit at `level`, `None` outside the window.
    #[must_use]
    pub fn bit(&self, kind: VisType, level: usize, cell: [i32; 2]) -> Option<bool> {
        let side = (GRID >> level) as i32;
        if level >= LEVELS || !(0..side).contains(&cell[0]) || !(0..side).contains(&cell[1]) {
            return None;
        }
        let plane = self.planes.get(kind as usize)?.get(level)?;
        let word = plane.get(cell[1] as usize * words(level) + (cell[0] as usize >> 5))?;
        Some(word & (1 << (cell[0] & 31)) != 0)
    }

    /// The props partition's query: the 1536-unit cell holding world `(x, y)` at [`PROP_LEVEL`].
    /// Outside the window, neither list.
    #[must_use]
    pub fn prop(&self, position: [f32; 2]) -> PropVis {
        let Some(window) = self.window.filter(|_| self.swept) else {
            return PropVis::ALL;
        };
        let size = TILE * (CELL_TILES << PROP_LEVEL) as f32;
        let part = [
            ((position[0] - self.min_x) / size).floor(),
            ((self.max_y - position[1]) / size).floor(),
        ];
        if !part.iter().all(|v| v.is_finite()) {
            return PropVis::ALL;
        }
        let per = CELL_TILES << PROP_LEVEL;
        let cell = [
            part[0] as i32 - window[0].div_euclid(per),
            part[1] as i32 - window[1].div_euclid(per),
        ];
        PropVis {
            normal: self.bit(VisType::Normal, PROP_LEVEL, cell) == Some(true),
            reflected: self.bit(VisType::Reflected, PROP_LEVEL, cell) == Some(true),
        }
    }

    /// The props partition cells a prop at world `position` with bin radius `radius` sits in: its
    /// square `[x − r, x + r] × [y − r, y + r]` clamped to the map rect, then `[floor, ceil)` in
    /// [`PROP_LEVEL`] cells from the rect's top-left (y flipped). `None`: the clamped square is
    /// empty, so the client keeps the prop in no cell and never draws it.
    #[must_use]
    pub fn prop_cells(&self, position: [f32; 2], radius: f32) -> Option<PropCells> {
        self.square_cells(PROP_LEVEL, position, radius)
    }

    /// [`MapVis::prop_cells`] at `level`.
    fn square_cells(&self, level: usize, position: [f32; 2], radius: f32) -> Option<PropCells> {
        let size = TILE * (CELL_TILES << level) as f32;
        let max_x = self.min_x + self.tiles[0] as f32 * TILE;
        let min_y = self.max_y - self.tiles[1] as f32 * TILE;
        let x0 = (position[0] - radius).max(self.min_x);
        let x1 = (position[0] + radius).min(max_x);
        let y0 = (position[1] - radius).max(min_y);
        let y1 = (position[1] + radius).min(self.max_y);
        if !(x0 < x1 && y0 < y1) {
            return None;
        }
        Some(PropCells {
            min: [
                ((x0 - self.min_x) / size).floor() as i32,
                ((self.max_y - y1) / size).floor() as i32,
            ],
            max: [
                ((x1 - self.min_x) / size).ceil() as i32,
                ((self.max_y - y0) / size).ceil() as i32,
            ],
        })
    }

    /// An agent's partition cells: its square of `radius` about `position` at [`AGENT_LEVEL`], as
    /// [`MapVis::prop_cells`] counts them. `None`: the square misses the map, so the agent is in no
    /// cell.
    #[must_use]
    pub fn agent_cells(&self, position: [f32; 2], radius: f32) -> Option<PropCells> {
        self.square_cells(AGENT_LEVEL, position, radius)
    }

    /// The cells of a `level` partition (props, agents) kept this frame from `eye`: `[eye cell -
    /// radius, eye cell + radius)`, clamped to the partition's grid, each kept when either plane
    /// has its bit. The client masks its planes by the view's top-down frustum footprint before
    /// reducing them to the coarser levels, while Eden's draw planes leave that AND out; so a cell
    /// is kept here when one of its level-0 cells has a bit and meets `view` (`None`: no AND). An
    /// agent or prop behind the camera is culled; one off the screen's edge in a cell the view
    /// reaches is kept. `None` before the first sweep (every object kept).
    #[must_use]
    pub fn working_cells(
        &self,
        level: usize,
        eye: [f32; 3],
        radius: i32,
        view: Option<&crate::props::effects::Footprint>,
    ) -> Option<WorkingCells> {
        let window = self.window.filter(|_| self.swept && level < LEVELS)?;
        // The eye clamped into the map rect, in tiles from its top-left (y down), then in cells.
        let max_x = self.min_x + self.tiles[0] as f32 * TILE;
        let min_y = self.max_y - self.tiles[1] as f32 * TILE;
        let tile = [
            ((eye[0].clamp(self.min_x, max_x - 1.0) - self.min_x) / TILE).floor(),
            ((self.max_y - eye[1].clamp(min_y, self.max_y - 1.0)) / TILE).floor(),
        ];
        if !tile.iter().all(|v| v.is_finite()) {
            return None;
        }
        let per = CELL_TILES << level;
        // The partition's own grid: the rect truncated to whole cells.
        let dims = self.tiles.map(|t| t / per);
        let at = tile.map(|t| t as i32 / per);
        // The same planes, cell and view answer the same.
        let key = CellsKey {
            generation: self.generation,
            level,
            radius,
            at,
            view: view.cloned(),
        };
        if let Some(cells) = self.cells.get(&key) {
            return Some(cells);
        }
        let min = [0, 1].map(|axis| (at[axis] - radius).max(0));
        let max = [0, 1].map(|axis| (at[axis] + radius).min(dims[axis]).max(min[axis]));
        // Level-0 cells: 192 units, `2^level` per side of a `level` cell.
        let origin = window.map(|w| w.div_euclid(CELL_TILES));
        let size = TILE * CELL_TILES as f32;
        let sub = 1_i32 << level;
        let seen = |m: [i32; 2]| {
            let cell = [m[0] - origin[0], m[1] - origin[1]];
            let bit = [VisType::Normal, VisType::Reflected]
                .into_iter()
                .any(|kind| self.bit(kind, 0, cell) == Some(true));
            bit && view.is_none_or(|view| {
                let x0 = self.min_x + m[0] as f32 * size;
                let y1 = self.max_y - m[1] as f32 * size;
                view.meets([x0, y1 - size, x0 + size, y1])
            })
        };
        let mut kept = Vec::new();
        for row in min[1]..max[1] {
            for column in min[0]..max[0] {
                kept.push(
                    (0..sub).any(|dy| (0..sub).any(|dx| seen([column * sub + dx, row * sub + dy]))),
                );
            }
        }
        let cells = WorkingCells { min, max, kept };
        self.cells.put(key, &cells);
        Some(cells)
    }

    /// The [`PROP_LEVEL`] planes in the cells [`MapVis::prop_cells`] counts,
    /// `None` before the first sweep (every cell visible).
    #[must_use]
    pub fn prop_planes(&self) -> Option<PropPlanes> {
        let window = self.window.filter(|_| self.swept)?;
        let per = CELL_TILES << PROP_LEVEL;
        let side = GRID >> PROP_LEVEL;
        let plane = |kind: VisType| -> Vec<bool> {
            (0..side * side)
                .map(|at| {
                    let cell = [(at % side) as i32, (at / side) as i32];
                    self.bit(kind, PROP_LEVEL, cell) == Some(true)
                })
                .collect()
        };
        Some(PropPlanes {
            origin: window.map(|w| w.div_euclid(per)),
            side,
            normal: plane(VisType::Normal),
            reflected: plane(VisType::Reflected),
        })
    }

    /// The `level` cell holding world `position`, counted from the map rect's top-left (y flipped),
    /// as [`MapVis::prop_cells`] counts: the zone chunk of a mip-`level + 1` foliage prop. `None`
    /// for a non-finite position.
    #[must_use]
    pub fn cell(&self, position: [f32; 2], level: usize) -> Option<[i32; 2]> {
        let size = TILE * (CELL_TILES << level) as f32;
        let cell = [
            ((position[0] - self.min_x) / size).floor(),
            ((self.max_y - position[1]) / size).floor(),
        ];
        cell.iter()
            .all(|v| v.is_finite())
            .then(|| cell.map(|v| v as i32))
    }

    /// `level`'s two planes as words, `None` before the first sweep (every
    /// cell visible) or past [`LEVELS`].
    #[must_use]
    pub fn level_planes(&self, level: usize) -> Option<LevelPlanes> {
        let window = self.window.filter(|_| self.swept && level < LEVELS)?;
        let per = CELL_TILES << level;
        let [normal, reflected] = [VisType::Normal, VisType::Reflected]
            .map(|kind| self.planes[kind as usize][level].clone());
        Some(LevelPlanes {
            level,
            origin: window.map(|w| w.div_euclid(per)),
            side: GRID >> level,
            words: words(level),
            normal,
            reflected,
        })
    }

    /// Whether `eye` is below every vertex of its own vis cell (z is down):
    /// a camera under the ground, which the client never has. Its sweep
    /// would cull from inside the terrain.
    #[must_use]
    pub fn eye_buried(&self, eye: [f32; 3]) -> bool {
        let Some(window) = self.window else {
            return false;
        };
        let tile = [
            ((eye[0] - self.min_x) / TILE).floor() as i32,
            ((self.max_y - eye[1]) / TILE).floor() as i32,
        ];
        let cell = [0, 1].map(|axis| (tile[axis] - window[axis]).div_euclid(CELL_TILES));
        if !cell.iter().all(|c| (0..GRID as i32).contains(c)) {
            return false;
        }
        self.grid
            .get(cell[1] as usize * GRID + cell[0] as usize)
            .is_some_and(|range| range.max.is_finite() && eye[2] > range.max)
    }

    /// Copies the window's blocks into the grid.
    fn fill_grid(&mut self, window: [i32; 2]) {
        self.grid.fill(OFF_MAP);
        let low = window.map(|w| w.max(0));
        let high = [0, 1].map(|axis| self.tiles[axis].min(window[axis] + WINDOW_TILES));
        let mut global_min = f32::INFINITY;
        let (bx0, by0) = (
            low[0].div_euclid(BLOCK_TILES),
            low[1].div_euclid(BLOCK_TILES),
        );
        let (bx1, by1) = (
            ceil_div(high[0], BLOCK_TILES),
            ceil_div(high[1], BLOCK_TILES),
        );
        for by in by0..by1 {
            for bx in bx0..bx1 {
                let Some(block) = self.blocks.get(by as usize * self.blocks_x + bx as usize) else {
                    continue;
                };
                global_min = global_min.min(block.min);
                let column0 = (bx * BLOCK_TILES - window[0]).div_euclid(CELL_TILES);
                let row0 = (by * BLOCK_TILES - window[1]).div_euclid(CELL_TILES);
                for (index, range) in block.cells.iter().enumerate() {
                    let column = column0 + (index % BLOCK_CELLS) as i32;
                    let row = row0 + (index / BLOCK_CELLS) as i32;
                    if (0..GRID as i32).contains(&column)
                        && (0..GRID as i32).contains(&row)
                        && let Some(slot) = self.grid.get_mut(row as usize * GRID + column as usize)
                    {
                        *slot = *range;
                    }
                }
            }
        }
        for i in 0..GRID {
            for at in [i, (GRID - 1) * GRID + i, i * GRID, i * GRID + GRID - 1] {
                if let Some(slot) = self.grid.get_mut(at) {
                    *slot = RING;
                }
            }
        }
        self.global_min = global_min;
    }

    /// The border walk.
    fn sweep(&mut self) {
        for plane in &mut self.planes {
            plane[0].fill(0);
        }
        let stop = (self.global_min - STOP_MARGIN).min(self.eye_z);
        let [ex, ey] = self.eye_cell;
        let (mut x, mut y) = (GRID_LAST, ey);
        let mut previous_short = false;
        loop {
            let c = i32::from(x > ex || (x == ex && y < ey));
            let d = i32::from(y < ey || (y == ey && x < ex));
            let mut far = f32::INFINITY;
            self.cast_ray([ex - d + 1, ey - c + 1], [x + d, y + c], stop, &mut far);
            let short = far < SHORT_RAY_STEPS;
            if short || previous_short {
                self.cast_ray([ex + d, ey + c], [x - d + 1, y - c + 1], stop, &mut far);
            }
            previous_short = short;
            if x == GRID_LAST && y != GRID_LAST {
                y += 1;
                if y == ey {
                    return;
                }
            } else if y == 0 {
                x += 1;
            } else if x == 0 {
                y -= 1;
            } else {
                x -= 1;
            }
        }
    }

    /// Casts one ray.
    fn cast_ray(&mut self, from: [i32; 2], to: [i32; 2], stop: f32, far: &mut f32) {
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        let (sx, sy) = (dx.signum(), dy.signum());
        let (adx, ady) = (dx.abs(), dy.abs());
        let x_major = ady <= adx;
        let (a, b) = octant_offsets(dx, dy, x_major);
        let mut ray = Ray {
            h: self.eye_z,
            eye_z: self.eye_z,
            slope: f32::INFINITY,
            steps: 0.0,
            below: false,
            stop,
        };
        let (mut x, mut y) = (from[0], from[1]);
        let mut err = 0;
        for _ in 0..MAX_RAY_STEPS {
            if x_major {
                x += sx;
            } else {
                y += sy;
            }
            ray.h += ray.slope;
            let cell_a = clamp_cell([x + a[0], y + a[1]]);
            if ray.h <= stop {
                self.end(&ray, cell_a);
                return;
            }
            ray.steps += 1.0;
            if !self.sample(&mut ray, cell_a, far) {
                return;
            }
            let minor = if x_major {
                err += ady;
                err >= adx
            } else {
                err += adx;
                err >= ady
            };
            if minor {
                if x_major {
                    err -= adx;
                    y += sy;
                } else {
                    err -= ady;
                    x += sx;
                }
                if !self.sample(&mut ray, clamp_cell([x + b[0], y + b[1]]), far) {
                    return;
                }
            }
        }
    }

    /// One sampled cell. `false` when the ray ended.
    fn sample(&mut self, ray: &mut Ray, cell: [usize; 2], far: &mut f32) -> bool {
        let range = self
            .grid
            .get(cell[1] * GRID + cell[0])
            .copied()
            .unwrap_or(RING);
        if ray.h <= range.min {
            *far = far.min(ray.steps);
            return true;
        }
        if range.max < ray.h {
            ray.h = range.max;
            if ray.h <= ray.stop {
                self.end(ray, cell);
                return false;
            }
            ray.slope = (ray.h - ray.eye_z) / ray.steps;
        }
        ray.below |= self.sea <= ray.h;
        self.set(VisType::Normal, cell);
        if ray.below {
            self.set(VisType::Reflected, cell);
        }
        true
    }

    /// The ray stopped: looking down at the map edge counts as reflected.
    fn end(&mut self, ray: &Ray, cell: [usize; 2]) {
        if ray.h.to_bits() == f32::MIN.to_bits() && ray.slope > 0.0 {
            self.set(VisType::Reflected, cell);
        }
    }

    /// Sets a level-0 bit.
    fn set(&mut self, kind: VisType, cell: [usize; 2]) {
        let plane = &mut self.planes[kind as usize][0];
        if let Some(word) = plane.get_mut(cell[1] * words(0) + (cell[0] >> 5)) {
            *word |= 1 << (cell[0] & 31);
        }
    }

    /// Levels 1..5: each cell ORs the 2 x 2 below it.
    fn build_mips(&mut self) {
        for plane in &mut self.planes {
            for level in 1..LEVELS {
                let (done, rest) = plane.split_at_mut(level);
                let (Some(below), Some(out)) = (done.last(), rest.first_mut()) else {
                    continue;
                };
                out.fill(0);
                let side = GRID >> level;
                for row in 0..side {
                    for column in 0..side {
                        let any = [(0, 0), (1, 0), (0, 1), (1, 1)].iter().any(|&(i, j)| {
                            let (c, r) = (column * 2 + i, row * 2 + j);
                            below
                                .get(r * words(level - 1) + (c >> 5))
                                .is_some_and(|w| w & (1 << (c & 31)) != 0)
                        });
                        if any && let Some(word) = out.get_mut(row * words(level) + (column >> 5)) {
                            *word |= 1 << (column & 31);
                        }
                    }
                }
            }
        }
    }
}

/// A ray's march state.
#[derive(Clone, Copy, Debug)]
struct Ray {
    h: f32,
    eye_z: f32,
    slope: f32,
    steps: f32,
    below: bool,
    stop: f32,
}

/// `ceil(a / b)` for `b > 0`.
/// The convex hull of `points`, counter-clockwise (Andrew's monotone chain).
fn convex_hull(mut points: Vec<[f32; 2]>) -> Vec<[f32; 2]> {
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    points.dedup();
    if points.len() < 3 {
        return points;
    }
    let cross = |o: [f32; 2], a: [f32; 2], b: [f32; 2]| {
        (a[0] - o[0]).mul_add(b[1] - o[1], -((a[1] - o[1]) * (b[0] - o[0])))
    };
    let mut hull: Vec<[f32; 2]> = Vec::with_capacity(points.len() * 2);
    for pass in [false, true] {
        let start = hull.len();
        let ordered: Box<dyn Iterator<Item = &[f32; 2]>> = if pass {
            Box::new(points.iter().rev())
        } else {
            Box::new(points.iter())
        };
        for &p in ordered {
            while hull.len() >= start + 2
                && hull
                    .get(hull.len() - 2..)
                    .is_some_and(|last| cross(last[0], last[1], p) <= 0.0)
            {
                hull.pop();
            }
            hull.push(p);
        }
        hull.pop();
    }
    hull
}

/// The x extent of convex polygon `hull` over the band `y0 <= y <= y1`:
/// its vertices inside the band and its edges' crossings of the band's two
/// lines. `None` when the band misses it.
fn band_span(hull: &[[f32; 2]], y0: f32, y1: f32) -> Option<(f32, f32)> {
    let mut span: Option<(f32, f32)> = None;
    let mut take = |x: f32| {
        span = Some(span.map_or((x, x), |(lo, hi)| (lo.min(x), hi.max(x))));
    };
    for (i, &a) in hull.iter().enumerate() {
        if (y0..=y1).contains(&a[1]) {
            take(a[0]);
        }
        let Some(&b) = hull.get((i + 1) % hull.len()) else {
            continue;
        };
        for y in [y0, y1] {
            if (a[1] - y) * (b[1] - y) < 0.0 {
                let t = (y - a[1]) / (b[1] - a[1]);
                take(t.mul_add(b[0] - a[0], a[0]));
            }
        }
    }
    span
}

const fn ceil_div(a: i32, b: i32) -> i32 {
    (a + b - 1).div_euclid(b)
}

/// The ray cast's clamp: an index past 399 (or negative, as unsigned) is 399.
fn clamp_cell(cell: [i32; 2]) -> [usize; 2] {
    cell.map(|v| {
        if (0..=GRID_LAST).contains(&v) {
            v as usize
        } else {
            GRID_LAST as usize
        }
    })
}

/// The two sampled cells' offsets from the lattice point, `(A, B)`.
const fn octant_offsets(dx: i32, dy: i32, x_major: bool) -> ([i32; 2], [i32; 2]) {
    if dx > 0 && dy >= 0 {
        if x_major {
            ([-1, 0], [-1, 0])
        } else {
            ([0, -1], [-1, 0])
        }
    } else if dx <= 0 && dy > 0 {
        if x_major {
            ([0, 0], [-1, -1])
        } else {
            ([-1, -1], [-1, -1])
        }
    } else if dx < 0 && dy <= 0 {
        if x_major {
            ([0, -1], [0, -1])
        } else {
            ([-1, 0], [0, -1])
        }
    } else if x_major {
        ([-1, -1], [0, 0])
    } else {
        ([0, 0], [0, 0])
    }
}

/// One block's cells from the bordered heights: each sample `min(h, 0)`
/// (NaN as 0), each cell the 3 x 3 vertices it spans, `min` raised by the max
/// agent height, then lowered by the `VisData` floor.
fn build_block(
    terrain: &VisTerrain<'_>,
    block: [usize; 2],
    floor: Option<&[f32; VIS_CELL_SAMPLES]>,
) -> Block {
    let columns = terrain.columns as usize;
    let rows = terrain.rows as usize;
    let heights = terrain.heights;
    let sample = |column: usize, row: usize| -> f32 {
        let column = column.min(columns.saturating_sub(1));
        let row = row.min(rows.saturating_sub(1));
        let h = heights.get(row * columns + column).copied().unwrap_or(0.0);
        if h <= 0.0 { h } else { 0.0 }
    };
    let agent = terrain.max_agent_height;
    let base = block.map(|b| b * BLOCK_TILES as usize);
    let mut cells = [OFF_MAP; BLOCK_CELLS * BLOCK_CELLS];
    let mut min = f32::INFINITY;
    for (index, cell) in cells.iter_mut().enumerate() {
        let (c, r) = (index % BLOCK_CELLS, index / BLOCK_CELLS);
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        for j in 0..=2 {
            for i in 0..=2 {
                let h = sample(base[0] + c * 2 + i, base[1] + r * 2 + j);
                lo = lo.min(h);
                hi = hi.max(h);
            }
        }
        lo -= agent;
        min = min.min(lo);
        if let Some(&f) = floor.and_then(|f| f.get(index))
            && f < lo
        {
            lo = f;
        }
        *cell = Range { min: lo, max: hi };
    }
    Block { cells, min }
}

#[cfg(test)]
mod tests;
