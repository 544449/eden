//! The input guide's rows: which pad button hints the guide shows, per
//! context and the modifier held, and the badge image of a button.
//!
//! | Rule | Item |
//! |---|---|
//! | The rows `{button, text, modifier, context}`, grouped by context: 0 (12 rows), 2 (1), 1 (13) | [`ROWS`] |
//! | A context's rows run from its first while the row's context is that one | [`definition`] |
//! | No modifier held: only modifier-0 rows; modifier `n` held (the stack's top): only modifier-`n` rows | [`definition`] |
//! | The guide's `index`-th row is the `index`-th row that passes | [`definition`] |
//! | The badge sheet: 64 × 64 cells in a 256 × 512 sheet, cell `button − 1`, buttons 1 ..= 20 | [`badge_cell`] |

/// The world map's guide.
pub const WORLD_MAP: u8 = 2;

/// The badge sheet's file.
pub const BADGE_SHEET: u32 = 382_156;
/// One badge's size in texels.
pub const BADGE_CELL: [u32; 2] = [64, 64];
/// The sheet's size in texels.
pub const BADGE_SHEET_SIZE: [u32; 2] = [256, 512];

/// One guide row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuideRow {
    /// The pad button (`eden_platform::gamepad::button` bits).
    pub button: u8,
    /// The hint's client string.
    pub text: u32,
    /// The modifier set the row shows with (0: none).
    pub modifier: u8,
    /// The guide's context.
    pub context: u8,
}

const fn row(button: u8, text: u32, modifier: u8, context: u8) -> GuideRow {
    GuideRow {
        button,
        text,
        modifier,
        context,
    }
}

const RS: u8 = 12;
const RB: u8 = 8;
const Y: u8 = 4;
const D_DOWN: u8 = 13;
const D_LEFT: u8 = 14;
const D_UP: u8 = 15;
const D_RIGHT: u8 = 16;

/// The client's table, in its order.
pub const ROWS: [GuideRow; 26] = [
    row(D_LEFT, 0x1_36e6, 0, 0),
    row(D_RIGHT, 0x1_36e7, 0, 0),
    row(D_UP, 0x1_36dc, 1, 0),
    row(D_DOWN, 0x1_36dc, 1, 0),
    row(D_LEFT, 0x1_36dd, 1, 0),
    row(D_RIGHT, 0x1_36de, 1, 0),
    row(RS, 0x1_36e0, 1, 0),
    row(D_UP, 0x1_36e1, 2, 0),
    row(D_DOWN, 0x1_36e2, 2, 0),
    row(D_LEFT, 0x1_36e3, 2, 0),
    row(D_RIGHT, 0x1_36e4, 2, 0),
    row(RS, 0x1_36e5, 2, 0),
    row(RB, 0x1_36df, 0, 2),
    row(Y, 0x1_36db, 0, 1),
    row(D_LEFT, 0x1_36e6, 0, 1),
    row(D_RIGHT, 0x1_36e7, 0, 1),
    row(D_UP, 0x1_36dc, 1, 1),
    row(D_DOWN, 0x1_36dc, 1, 1),
    row(D_LEFT, 0x1_36dd, 1, 1),
    row(D_RIGHT, 0x1_36de, 1, 1),
    row(RS, 0x1_36e0, 1, 1),
    row(D_UP, 0x1_36e1, 2, 1),
    row(D_DOWN, 0x1_36e2, 2, 1),
    row(D_LEFT, 0x1_36e3, 2, 1),
    row(D_RIGHT, 0x1_36e4, 2, 1),
    row(RS, 0x1_36e5, 2, 1),
];

/// Each context's first row in [`ROWS`].
const STARTS: [usize; 3] = [0, 13, 12];

/// The `index`-th row of `context` shown while modifier `held` (0: none,
/// else the modifier stack's top) is held.
#[must_use]
pub fn definition(index: usize, context: u8, held: u8) -> Option<GuideRow> {
    let start = *STARTS.get(usize::from(context))?;
    ROWS.get(start..)?
        .iter()
        .take_while(|r| r.context == context)
        .filter(|r| r.modifier == held)
        .nth(index)
        .copied()
}

/// The badge of pad `button`: its cell in [`BADGE_SHEET`] (`button − 1`);
/// `None` for no button or one past the sheet's 20.
#[must_use]
pub const fn badge_cell(button: u8) -> Option<u32> {
    match button {
        1..=20 => Some(button.saturating_sub(1) as u32),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(context: u8, held: u8) -> Vec<(u8, u32)> {
        (0..)
            .map_while(|i| definition(i, context, held))
            .map(|r| (r.button, r.text))
            .collect()
    }

    #[test]
    fn the_guide_rows_follow_context_and_modifier() {
        assert_eq!(texts(0, 0), [(D_LEFT, 0x1_36e6), (D_RIGHT, 0x1_36e7)]);
        assert_eq!(texts(0, 1).len(), 5);
        assert_eq!(texts(0, 2)[4], (RS, 0x1_36e5));
        assert_eq!(texts(WORLD_MAP, 0), [(RB, 0x1_36df)]);
        assert!(texts(WORLD_MAP, 1).is_empty(), "no modifier rows");
        assert_eq!(texts(1, 0)[0], (Y, 0x1_36db));
        assert_eq!(texts(1, 0).len(), 3);
        assert_eq!(texts(1, 2), texts(0, 2));
        assert!(definition(0, 3, 0).is_none());
        assert_eq!(badge_cell(1), Some(0));
        assert_eq!(badge_cell(16), Some(15));
        assert_eq!(badge_cell(0), None);
        assert_eq!(badge_cell(21), None);
    }
}
