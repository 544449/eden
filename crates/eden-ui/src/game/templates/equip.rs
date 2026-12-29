//! The equipment template's preview: a row of item pictures under the
//! profession's name, in the order of the code, each piece with its upgrades
//! right under it.
//!
//! | Here | What it is |
//! |---|---|
//! | [`CELL`] | the cell, `29.25 × 36` for a piece and for an upgrade |
//! | [`EquipSummary::width`], [`EquipSummary::height`] | 36 a piece, 36 × the longest column |
//! | [`SummaryPiece`] | a piece and its upgrades, with a `PvP` item's and its unlocks' pictures |
//! | [`EquipSummary::refused`] | the profession's name in the error tags (`<c=@Warning>`) |
//!
//! The width asked for counts 36 a piece, not 29.25. The name takes the error
//! tags while the character has another primary.

use eden_client::ui_art::ItemDye;

use crate::game::inventory::{SlotItem, draw_slot};
use crate::game::{DrawList, Rect, Resources, UiScale, Unit};

/// A picture's cell.
pub const CELL: [Unit; 2] = [29.25, 36.0];
/// The width a piece counts for in the row's asked width.
const PIECE_W: Unit = 36.0;

/// An item's picture: its model and dye; `None` for an item without a model
/// (the cell shows its background alone).
pub type Picture = Option<(u32, ItemDye)>;

/// One piece of the template: a column of the preview.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SummaryPiece {
    /// The item.
    pub item: Picture,
    /// Its upgrades, top down.
    pub upgrades: Vec<Picture>,
}

impl SummaryPiece {
    /// The column's pictures, top down.
    fn pictures(&self) -> impl Iterator<Item = &Picture> {
        std::iter::once(&self.item).chain(&self.upgrades)
    }
}

/// What the preview shows of an equipment template.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EquipSummary {
    /// The profession line's colour when the character has another primary.
    pub refused: Option<[u8; 4]>,
    /// The pieces, left to right.
    pub pieces: Vec<SummaryPiece>,
}

impl EquipSummary {
    /// The row's height.
    pub(super) fn height(&self) -> Unit {
        let rows = self
            .pieces
            .iter()
            .map(|p| p.upgrades.len().saturating_add(1))
            .max()
            .unwrap_or(0);
        CELL[1] * count(rows)
    }

    /// The width the row asks for.
    pub(super) fn width(&self) -> Unit {
        PIECE_W * count(self.pieces.len())
    }

    /// The cells of a row whose top left is `at`: `(piece, row, rect)`, row
    /// 0 the piece itself.
    fn cells(&self, at: [Unit; 2]) -> impl Iterator<Item = (usize, usize, Rect, &Picture)> {
        self.pieces.iter().enumerate().flat_map(move |(i, piece)| {
            piece.pictures().enumerate().map(move |(row, picture)| {
                let rect = Rect::new(
                    at[0] + CELL[0] * count(i),
                    at[1] + CELL[1] * count(row),
                    CELL[0],
                    CELL[1],
                );
                (i, row, rect, picture)
            })
        })
    }

    /// The cell under `p` in a row whose top left is `at`.
    pub(super) fn cell_at(&self, at: [Unit; 2], p: [Unit; 2]) -> Option<(usize, usize, Rect)> {
        self.cells(at)
            .find(|(_, _, r, _)| r.hit(p))
            .map(|(i, row, r, _)| (i, row, r))
    }

    /// Draws the row at `at`.
    pub(super) fn draw(
        &self,
        at: [Unit; 2],
        out: &mut DrawList,
        res: &mut Resources,
        scale: &UiScale,
    ) {
        for (_, _, rect, picture) in self.cells(at) {
            let item = picture.map(|(file_id, dye)| SlotItem {
                flags: dye.flags,
                color: dye.color,
                material: dye.material,
                ..SlotItem::model_image(file_id)
            });
            draw_slot(item.as_ref(), None, 0, rect, out, res, scale);
        }
    }
}

/// A count of cells.
fn count(n: usize) -> Unit {
    Unit::from(u8::try_from(n).unwrap_or(u8::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(upgrades: usize) -> SummaryPiece {
        SummaryPiece {
            item: None,
            upgrades: vec![None; upgrades],
        }
    }

    /// The asked size's numbers: 36 a piece wide, 36 a row high, the
    /// longest column's. Catches the cell's 29.25 taken for the width.
    #[test]
    fn the_row_asks_for_the_clients_size() {
        let none = EquipSummary::default();
        assert_eq!((none.width(), none.height()), (0.0, 0.0));
        let row = EquipSummary {
            refused: None,
            pieces: vec![piece(3), piece(0), piece(1)],
        };
        assert_eq!((row.width(), row.height()), (108.0, 144.0));
    }

    /// A point finds the piece and its upgrades in their exact cells, and
    /// nothing under a piece without upgrades.
    #[test]
    fn a_point_finds_the_piece_and_its_upgrade() {
        let row = EquipSummary {
            refused: None,
            pieces: vec![piece(2), piece(0)],
        };
        let at = [10.0, 20.0];
        let cell = |p| row.cell_at(at, p).map(|(i, r, _)| (i, r));
        assert_eq!(cell([11.0, 21.0]), Some((0, 0)));
        assert_eq!(cell([11.0, 20.0 + 36.0 * 2.5]), Some((0, 2)));
        assert_eq!(cell([10.0 + 29.5, 21.0]), Some((1, 0)));
        assert_eq!(cell([10.0 + 29.5, 20.0 + 36.5]), None);
        assert_eq!(cell([9.0, 21.0]), None);
        assert_eq!(
            row.cell_at(at, [40.0, 30.0]).map(|(_, _, r)| r),
            Some(Rect::new(39.25, 20.0, 29.25, 36.0))
        );
    }
}
