//! Path tag 13: the obstacle map — the zone scatter's collision circles
//! bucketed on a 1024-unit grid.
//!
//! # Precision
//!
//! | routine | where it rounds |
//! |---|---|
//! | creating the obstacle map | `(max − min) · (1/1024)`, one `f32` store, then a float-to-unsigned ceil |
//! | adding an obstacle | each box side `(p ± r) ± 100` two ops, one store; the clamps compare `f32`s; the area `(y1 − y0)·(x1 − x0)` three ops, one store, compared with 0; each cell bound `(a − b)·(1/1024)` two ops, one store, then `Ceil`/`Floor` |

use std::cmp::Ordering;

use eden_compat::table_math::{f32_to_u32_ceil, f32_to_u32_floor};

use super::PathBloatError;

/// The grid's cell size, as its reciprocal.
const INV_CELL: f64 = 1.0 / 1024.0;
/// The margin around each circle.
const MARGIN: f64 = 100.0;
/// Bytes of the grid header: `u16` width, height, circle copies.
const HEADER_LEN: usize = 6;
/// Bytes of one cell: `u8` count, `u16` first.
const CELL_LEN: usize = 3;
/// Bytes of one circle: `f32` x, y, radius.
const CIRCLE_LEN: usize = 12;

/// One zone placement as the obstacle builder reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::map::bloat) struct Placement {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
}

#[allow(clippy::cast_possible_truncation, reason = "the client stores an f32")]
const fn store(v: f64) -> f32 {
    v as f32
}

fn to_usize(v: u32) -> usize {
    usize::try_from(v).unwrap_or(usize::MAX)
}

/// The tag-13 payload for `places`, over the map rect
/// `{min_x, min_y, max_x, max_y}`. `max_cells` caps the grid's cells, and
/// with the record's `u16` total the circle-cell pairs.
///
/// Every count is narrowed to its field by a checked conversion: past one,
/// [`PathBloatError::FieldWidth`] (a cell's `u8` count, the `u16` width or
/// height) or [`PathBloatError::TooManyObstacles`] (the `u16` total). The
/// client exports its byte and `u16`s unchecked (the obstacle map
/// export); wrapped, they would name the wrong circles or leave a record
/// that will not parse. Retail is byte-identical and never comes near.
pub(super) fn obstacle_map(
    rect: [f32; 4],
    places: &[Placement],
    max_cells: usize,
) -> Result<Vec<u8>, PathBloatError> {
    let [min_x, min_y, max_x, max_y] = rect.map(f64::from);
    let gw = f32_to_u32_ceil(store((max_x - min_x) * INV_CELL));
    let gh = f32_to_u32_ceil(store((max_y - min_y) * INV_CELL));
    let cells = to_usize(gw).saturating_mul(to_usize(gh));
    if cells > max_cells {
        return Err(PathBloatError::TooManyObstacles { cap: max_cells });
    }
    let max_copies = max_cells.min(usize::from(u16::MAX));
    let mut lists: Vec<Vec<[f32; 3]>> = vec![Vec::new(); cells];
    let mut total = 0_usize;
    for p in places {
        #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
        if p.radius == 0.0 {
            continue;
        }
        // The obstacle add's assertion: a negative or NaN radius.
        if p.radius
            .partial_cmp(&0.0)
            .is_none_or(|o| o == Ordering::Less)
        {
            return Err(PathBloatError::Obstacle);
        }
        let (px, py, r) = (f64::from(p.x), f64::from(p.y), f64::from(p.radius));
        let x0 = store(px - r - MARGIN);
        let y0 = store(py - r - MARGIN);
        let x1 = store(px + r + MARGIN);
        let y1 = store(py + r + MARGIN);
        let y1 = if y1 > rect[3] { rect[3] } else { y1 };
        let x1 = if x1 > rect[2] { rect[2] } else { x1 };
        let y0 = if y0 < rect[1] { rect[1] } else { y0 };
        let x0 = if x0 < rect[0] { rect[0] } else { x0 };
        // An inverted box.
        if x1 < x0 || y1 < y0 {
            return Err(PathBloatError::Obstacle);
        }
        let (x0, y0, x1, y1) = (f64::from(x0), f64::from(y0), f64::from(x1), f64::from(y1));
        #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
        if store((y1 - y0) * (x1 - x0)) == 0.0 {
            continue;
        }
        let row_end = f32_to_u32_ceil(store((max_y - y0) * INV_CELL));
        let col_end = f32_to_u32_ceil(store((x1 - min_x) * INV_CELL));
        let row0 = f32_to_u32_floor(store((max_y - y1) * INV_CELL));
        let col0 = f32_to_u32_floor(store((x0 - min_x) * INV_CELL));
        for row in row0..row_end {
            for col in col0..col_end {
                let at = to_usize(row)
                    .saturating_mul(to_usize(gw))
                    .saturating_add(to_usize(col));
                let list = lists.get_mut(at).ok_or(PathBloatError::Obstacle)?;
                list.push([p.x, p.y, p.radius]);
                total = total.saturating_add(1);
                if total > max_copies {
                    return Err(PathBloatError::TooManyObstacles { cap: max_copies });
                }
            }
        }
    }
    let narrow = |v: usize| u16::try_from(v).map_err(|_| PathBloatError::FieldWidth { bits: 16 });
    let header = [narrow(to_usize(gw))?, narrow(to_usize(gh))?, narrow(total)?];
    let mut out = Vec::with_capacity(
        HEADER_LEN
            .saturating_add(cells.saturating_mul(CELL_LEN))
            .saturating_add(total.saturating_mul(CIRCLE_LEN)),
    );
    for word in header {
        out.extend_from_slice(&word.to_le_bytes());
    }
    let mut first = 0_usize;
    for list in &lists {
        let n = u8::try_from(list.len()).map_err(|_| PathBloatError::FieldWidth { bits: 8 })?;
        let at = narrow(first)?;
        out.push(n);
        out.extend_from_slice(&at.to_le_bytes());
        first = first.saturating_add(list.len());
    }
    for list in &lists {
        for c in list {
            for v in c {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    Ok(out)
}
