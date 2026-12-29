//! The pathing map's height gradient (**OURS**: GWToolbox draws one flat grey). A grey ramp,
//! dark low to light high (the game's up is `-z`, so "high" is the smallest `z`), one ramp over
//! the whole map so a bridge at the bank's height reads continuous with it.
//!
//! - **Ground** (plane 0): one texel per [`RAMP_CELL`]-unit terrain cell over
//!   the overlay's bounds, the terrain's height at the cell's centre, baked
//!   into an image the ground mesh samples by world position
//!   ([`GroundHeights::uv`]); with contours, a darker texel where the height
//!   crosses a multiple of [`CONTOUR_STEP`] to the next cell.
//! - **Upper planes**: per vertex, [`HeightRange::grey`] of its lifted height.

/// A ground cell's side, world units: one terrain cell
/// (`eden_compat::intersect::CELL_SIZE`).
pub const RAMP_CELL: f32 = eden_compat::intersect::CELL_SIZE;
/// The most cells along one side (a malformed huge extent).
const MAX_CELLS_SIDE: usize = 1024;
/// The ramp's lowest grey.
pub const RAMP_DARK: u8 = 0x40;
/// The ramp's highest grey.
pub const RAMP_LIGHT: u8 = 0xE0;
/// The contour interval's default, world units (`EdenPref::PathingMapContourStep`).
pub const CONTOUR_STEP: f32 = 200.0;
/// How much darker a contour texel is than the ramp under it.
pub const CONTOUR_DARKEN: u8 = 0x38;

/// The map's height span, for one ramp over every plane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeightRange {
    /// The lowest point's `z` (the largest).
    pub low_z: f32,
    /// The highest point's `z` (the smallest).
    pub high_z: f32,
}

impl Default for HeightRange {
    fn default() -> Self {
        Self {
            low_z: 0.0,
            high_z: 0.0,
        }
    }
}

impl HeightRange {
    /// The span of the finite `zs`; `0..0` with none.
    pub fn of(zs: impl IntoIterator<Item = f32>) -> Self {
        let mut span: Option<Self> = None;
        for z in zs.into_iter().filter(|z| z.is_finite()) {
            let s = span.get_or_insert(Self {
                low_z: z,
                high_z: z,
            });
            s.low_z = s.low_z.max(z);
            s.high_z = s.high_z.min(z);
        }
        span.unwrap_or_default()
    }

    /// The ramp's grey at `z`: [`RAMP_DARK`] at the lowest point,
    /// [`RAMP_LIGHT`] at the highest, clamped; mid-grey for a flat map.
    #[must_use]
    pub fn grey(&self, z: f32) -> u8 {
        let span = self.low_z - self.high_z;
        let t = if span > f32::EPSILON && z.is_finite() {
            ((self.low_z - z) / span).clamp(0.0, 1.0)
        } else {
            0.5
        };
        let (dark, light) = (f32::from(RAMP_DARK), f32::from(RAMP_LIGHT));
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "between two u8 values"
        )]
        let g = (dark + (light - dark) * t).round() as u8;
        g
    }
}

/// The terrain's height per ground cell over the overlay's bounds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GroundHeights {
    /// The first cell's corner, world `x, y`.
    pub origin: [f32; 2],
    /// Cells along `x`.
    pub columns: usize,
    /// Cells along `y`.
    pub rows: usize,
    /// Row-major from `origin` (row 0 the smallest `y`): the height at each
    /// cell's centre.
    pub heights: Vec<f32>,
}

impl GroundHeights {
    /// `height` at every cell centre over `bounds` (`[x0, y0, x1, y1]`).
    pub fn sample(bounds: [f32; 4], height: &dyn Fn(f32, f32) -> f32) -> Self {
        let side = |extent: f32| {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a finite non-negative count, capped"
            )]
            let n = if extent.is_finite() && extent > 0.0 {
                (extent / RAMP_CELL).ceil() as usize
            } else {
                1
            };
            n.clamp(1, MAX_CELLS_SIDE)
        };
        let (columns, rows) = (side(bounds[2] - bounds[0]), side(bounds[3] - bounds[1]));
        let mut heights = Vec::with_capacity(columns.saturating_mul(rows));
        for row in 0..rows {
            for column in 0..columns {
                #[allow(clippy::cast_precision_loss, reason = "at most MAX_CELLS_SIDE")]
                let (x, y) = (
                    bounds[0] + (column as f32 + 0.5) * RAMP_CELL,
                    bounds[1] + (row as f32 + 0.5) * RAMP_CELL,
                );
                heights.push(height(x, y));
            }
        }
        Self {
            origin: [bounds[0], bounds[1]],
            columns,
            rows,
            heights,
        }
    }

    /// World `p` in the image's `0..1` coordinates.
    #[must_use]
    pub fn uv(&self, p: [f32; 2]) -> [f32; 2] {
        #[allow(clippy::cast_precision_loss, reason = "at most MAX_CELLS_SIDE")]
        let size = [
            self.columns.max(1) as f32 * RAMP_CELL,
            self.rows.max(1) as f32 * RAMP_CELL,
        ];
        [
            (p[0] - self.origin[0]) / size[0],
            (p[1] - self.origin[1]) / size[1],
        ]
    }

    /// Cell `(column, row)`'s height; `None` past the last column (not the
    /// next row's first cell).
    fn at(&self, column: usize, row: usize) -> Option<f32> {
        if column >= self.columns {
            return None;
        }
        self.heights
            .get(row.checked_mul(self.columns)?.checked_add(column)?)
            .copied()
    }

    /// The baked image: `([w, h], rgba)`, one opaque grey texel per cell
    /// ([`HeightRange::grey`]); `contours` (the interval, world units; a
    /// non-positive one draws none) darkens a cell whose height and its next
    /// cell's (right or down) straddle a multiple of it.
    #[must_use]
    pub fn image(&self, range: HeightRange, contours: Option<f32>) -> ([u32; 2], Vec<u8>) {
        let step = contours.filter(|s| *s > 0.0);
        let band = |z: f32| step.map_or(0.0, |s| (z / s).floor());
        let mut rgba = Vec::with_capacity(self.heights.len().saturating_mul(4));
        for row in 0..self.rows {
            for column in 0..self.columns {
                let z = self.at(column, row).unwrap_or(range.low_z);
                let mut g = range.grey(z);
                let crosses =
                    |n: Option<f32>| n.is_some_and(|n| band(n).total_cmp(&band(z)).is_ne());
                if step.is_some()
                    && (crosses(self.at(column.saturating_add(1), row))
                        || crosses(self.at(column, row.saturating_add(1))))
                {
                    g = g.saturating_sub(CONTOUR_DARKEN);
                }
                rgba.extend([g, g, g, 0xff]);
            }
        }
        let side = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        ([side(self.columns), side(self.rows)], rgba)
    }
}
