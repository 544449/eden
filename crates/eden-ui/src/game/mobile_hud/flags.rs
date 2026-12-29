//! **OURS**: where Eden's hero flag row stands on the mobile interface. The
//! client has its own five buttons on the compass; under a compass that reaches
//! past the left edge a long row would begin off the screen, with tiles too
//! small for a finger. It goes to the free place nearest the left edge
//! instead, on tiles of [`TILE_INCHES`].

use super::super::hero_flags::MAX_BUTTONS;
use super::super::{Rect, Unit, WindowKey};

/// The row's place among the mobile interface's. No window saves this key.
pub const FLAG_ROW: WindowKey = WindowKey(0xEF1A);
/// A tile's side, inches: the first that fits.
const TILE_INCHES: [f32; 3] = [0.5, 0.4, 0.3];
/// The tiles side by side: one row, else two.
const COLUMNS: [usize; 2] = [MAX_BUTTONS, WRAPPED];
/// The tiles side by side in the row wrapped once.
const WRAPPED: usize = MAX_BUTTONS.div_ceil(2);
/// The space to every other piece.
const GAP: Unit = 2.0;

/// How many tiles stand side by side in a row placed at `at`, and their side.
#[must_use]
pub fn grid(at: Rect) -> (usize, Unit) {
    let columns = if at.w > at.h * units(WRAPPED) {
        MAX_BUTTONS
    } else {
        WRAPPED
    };
    (columns, at.w / units(columns))
}

/// The place of a whole row (flag all, seven heroes, clear) in a HUD of
/// `size`, at least `margin` inside it: the largest tiles that are clear of
/// `taken` and, while any tiles can be, of `soft`.
#[must_use]
pub fn place_flags(
    size: [Unit; 2],
    units_per_inch: Unit,
    margin: Unit,
    taken: &[Rect],
    soft: &[Rect],
) -> Rect {
    let all: Vec<Rect> = taken.iter().chain(soft).copied().collect();
    for pieces in [all.as_slice(), taken] {
        for inches in TILE_INCHES {
            for columns in COLUMNS {
                let grid = grid_size((inches * units_per_inch).floor(), columns);
                if let Some(at) = free_place(size, margin, grid, pieces) {
                    return at;
                }
            }
        }
    }
    // No free place: the smallest tiles the screen's width takes, half way
    // down the left side.
    let [_, _, least] = TILE_INCHES;
    let widest = (size[0] - 2.0 * margin) / units(WRAPPED);
    let [w, h] = grid_size((least * units_per_inch).min(widest).floor(), WRAPPED);
    Rect::new(margin.ceil(), ((size[1] - h) * 0.5).round(), w, h)
}

/// The size of the whole row on `tile`s, `columns` side by side.
fn grid_size(tile: Unit, columns: usize) -> [Unit; 2] {
    [
        tile * units(columns),
        tile * units(MAX_BUTTONS.div_ceil(columns)),
    ]
}

/// The leftmost place for `[w, h]` clear of `pieces`, then the topmost: its
/// corner is the margin's, or just past a piece. On whole units, where the
/// tiles' cut corners stay clean.
fn free_place(size: [Unit; 2], margin: Unit, [w, h]: [Unit; 2], pieces: &[Rect]) -> Option<Rect> {
    let pieces = || pieces.iter().filter(|p| p.w > 0.0 && p.h > 0.0);
    let after = |ends: &mut Vec<Unit>| {
        ends.push(margin);
        for e in ends.iter_mut() {
            *e = e.ceil();
        }
        ends.sort_by(f32::total_cmp);
    };
    let mut xs: Vec<Unit> = pieces().map(|p| p.right() + GAP).collect();
    let mut ys: Vec<Unit> = pieces().map(|p| p.bottom() + GAP).collect();
    after(&mut xs);
    after(&mut ys);
    let free = |x: Unit, y: Unit| {
        x >= margin
            && y >= margin
            && x + w <= size[0] - margin
            && y + h <= size[1] - margin
            && pieces().all(|p| {
                x + w + GAP <= p.x
                    || p.right() + GAP <= x
                    || y + h + GAP <= p.y
                    || p.bottom() + GAP <= y
            })
    };
    xs.iter().find_map(|&x| {
        let y = ys.iter().copied().find(|&y| free(x, y))?;
        Some(Rect::new(x, y, w, h))
    })
}

/// A small count as units.
fn units(n: usize) -> Unit {
    f32::from(u8::try_from(n).unwrap_or(u8::MAX))
}
