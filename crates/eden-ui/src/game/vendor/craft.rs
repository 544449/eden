//! The crafter page's parts: the material
//! cells of a row and of the detail and the
//! skill point cell, laid out in code (there is no `[VnCraft-Item]` form).
//!
//! - `CraftParts`: the material cells and the skill point cell.
//! - a cell: one of four: the count left of a 16 × 16 icon ([`MATERIAL_IMAGES`] cell
//!   [`material_cell`]).
//! - [`CellView`]: the element, the need and what is had; [`SHORT`] when short, else
//!   [`ENOUGH`].
//! - the stat cell: the need, red [`STAT_SHORT`] when the character has less, else white, and
//!   [`STAT_IMAGE`].
//! - `CraftParts::place_row`: the row: the price right (80 × 14), a gap, the cells, the skill
//!   point cell, the image left (20 × 24), a gap, the name.
//! - `CraftParts::place_detail`: the detail's layout.
//! - the cells' order: right to left from the last cell, each at its native width, centred
//!   vertically.
//!
//! Eden's divergences: no tips on the cells (string `0x9ca` with `0x3cd` /
//! `0x3ce`); the detail's name band is 48 (its measured height is not taken).

use eden_client::ui_strings::StringKey;

use super::super::measure::{Measure, label_size};
use super::super::skills_window::parts::ImageList;
use super::super::strings::TextSlot;
use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::label::Label;
use super::super::{
    Blend, Control, DrawList, FrameId, FrameView, Rect, Resources, TextSource, Tree, Unit, skin,
};
use super::{GOLD_LABEL, add};

/// A formula's cell count.
pub const CELLS: usize = 4;
/// The material icons: `0x2a` cells of 16 × 16 in 128 × 128.
pub const MATERIAL_IMAGES: ImageList = ImageList {
    file: 143_027,
    cell: [16, 16],
    sheet: [128, 128],
};
/// The skill point cell's icon.
pub const STAT_IMAGE: u32 = 329_774;
/// A cell's icon side (`min(16, h)`).
pub const ICON: Unit = 16.0;
/// A material count short of the need (`0xfffc423b`).
pub const SHORT: [u8; 4] = [0xfc, 0x42, 0x3b, 0xff];
/// … enough (`0xffffeab8`, the gold label's).
pub const ENOUGH: [u8; 4] = GOLD_LABEL;
/// The stat count short (`0xffff0000`).
pub const STAT_SHORT: [u8; 4] = [0xff, 0x00, 0x00, 0xff];
/// … enough (`0xffffffff`).
pub const STAT_ENOUGH: [u8; 4] = [0xff; 4];
/// A plain number's string.
const NUMBER: u32 = 4;
/// The row's price: its size.
const GOLD_SIZE: [Unit; 2] = [80.0, 14.0];
/// The detail's quantity edit, in a band at least 48 tall.
const QUANTITY_SIZE: [Unit; 2] = [76.0, 32.0];
/// The detail's image.
const DETAIL_IMAGE: [Unit; 2] = [39.0, 48.0];
/// The detail's least band (quantity, image, name).
const DETAIL_BAND: Unit = 48.0;
/// The detail's cost column's least width.
const COLUMN_MIN: Unit = 80.0;
/// The detail's least cost block (with no quantity edit).
const COST_MIN: Unit = 32.0;
/// Cells past the material count are hidden; these two
/// elements' icons are swapped.
const SWAPPED: [(u32, u32); 2] = [(0x26, 0x28), (0x28, 0x26)];
/// Material element id values (`0..=0x29`).
const ELEMENTS: u32 = 0x2a;

/// The icon cell of `element` (identity but `0x26` ↔ `0x28`); `None` past the
/// table (the cell's icon is hidden).
#[must_use]
pub fn material_cell(element: u32) -> Option<u32> {
    if element >= ELEMENTS {
        return None;
    }
    Some(
        SWAPPED
            .iter()
            .find(|&&(from, _)| from == element)
            .map_or(element, |&(_, to)| to),
    )
}

/// One material cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellView {
    /// The material element id.
    pub element: u32,
    /// `count · n · q`.
    pub need: u32,
    /// How many of the element the player has.
    pub have: u32,
}

/// A row's or the detail's craft costs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CraftView {
    /// The material cells, in recipe order.
    pub cells: [Option<CellView>; CELLS],
    /// The stat cost and what the player has; `None`: the cell is hidden.
    pub stat: Option<(u32, u32)>,
}

/// A 16 × 16 icon from an image list cell, or a whole file.
#[derive(Debug)]
struct CellIcon {
    /// `Some(cell)` of [`MATERIAL_IMAGES`]; `None` draws [`STAT_IMAGE`].
    cell: Option<u32>,
}

impl Control for CellIcon {
    fn kind(&self) -> &'static str {
        "craft_cell_icon"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        match self.cell {
            Some(cell) => MATERIAL_IMAGES.draw(cell, view.rect, view, out, res),
            None => skin::image(
                out,
                res,
                STAT_IMAGE,
                None,
                view.rect,
                view.scale,
                [0xff; 4],
                Blend::Alpha,
            ),
        }
    }
}

/// One cell's frames: its count and its icon.
#[derive(Clone, Copy, Debug)]
struct Cell {
    text: FrameId,
    icon: FrameId,
    /// The count's key, for measuring.
    key: Option<StringKey>,
}

/// A row's or the detail's craft frames.
#[derive(Debug)]
pub(super) struct CraftParts {
    cells: [Cell; CELLS],
    stat: Cell,
}

/// Sets `id`'s rect when it changed (the code layout runs each frame).
pub(super) fn put(tree: &mut Tree, id: FrameId, r: Rect) {
    if tree.rect(id) != Some(r) {
        tree.set_rect(id, r);
    }
}

fn count_label(tree: &mut Tree, parent: FrameId) -> FrameId {
    let id = add(
        tree,
        parent,
        Box::new(Label::new(
            LabelText::Client(TextSlot::new(StringKey::Id(0))),
            TextSource::Runtime,
            u32::MAX,
            0,
            LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
        )),
    );
    tree.set_mouse_enabled(id, false);
    id
}

fn cell(tree: &mut Tree, parent: FrameId, icon: Option<u32>) -> Cell {
    let text = count_label(tree, parent);
    let icon = add(tree, parent, Box::new(CellIcon { cell: icon }));
    tree.set_mouse_enabled(icon, false);
    Cell {
        text,
        icon,
        key: None,
    }
}

impl CraftParts {
    /// The cells under `parent` (a row or the detail), hidden until
    /// [`Self::update`].
    pub(super) fn open(tree: &mut Tree, parent: FrameId) -> Self {
        let cells = std::array::from_fn(|_| cell(tree, parent, Some(0)));
        let stat = cell(tree, parent, None);
        let out = Self { cells, stat };
        out.show(tree, &CraftView::default());
        out
    }

    fn show(&self, tree: &mut Tree, v: &CraftView) {
        for (c, cv) in self.cells.iter().zip(&v.cells) {
            tree.set_visible(c.text, cv.is_some());
            tree.set_visible(
                c.icon,
                cv.is_some_and(|cv| material_cell(cv.element).is_some()),
            );
        }
        tree.set_visible(self.stat.text, v.stat.is_some());
        tree.set_visible(self.stat.icon, v.stat.is_some());
    }

    /// The icons, the material cells' then the stat cell's (tests).
    #[cfg(test)]
    pub(super) fn icons(&self) -> Vec<FrameId> {
        self.cells
            .iter()
            .chain([&self.stat])
            .map(|c| c.icon)
            .collect()
    }

    /// Fills the material cells and the stat cell.
    pub(super) fn update(&mut self, tree: &mut Tree, v: &CraftView) {
        self.show(tree, v);
        for (c, cv) in self.cells.iter_mut().zip(&v.cells) {
            let Some(cv) = cv else {
                c.key = None;
                continue;
            };
            if let Some(i) = tree.control_mut::<CellIcon>(c.icon) {
                i.cell = material_cell(cv.element);
            }
            c.key = StringKey::numbered(NUMBER, &[cv.need]);
            if let Some(l) = tree.control_mut::<Label>(c.text) {
                l.set_key(c.key.unwrap_or(StringKey::Id(0)));
                l.set_colour(Some(if cv.have < cv.need { SHORT } else { ENOUGH }));
            }
        }
        self.stat.key = v
            .stat
            .and_then(|(need, _)| StringKey::numbered(NUMBER, &[need]));
        if let (Some((need, have)), Some(l)) = (v.stat, tree.control_mut::<Label>(self.stat.text)) {
            l.set_key(self.stat.key.unwrap_or(StringKey::Id(0)));
            l.set_colour(Some(if have < need { STAT_SHORT } else { STAT_ENOUGH }));
        }
    }

    /// A cell's native width (its count's, then the icon), 0 while its
    /// text has not landed.
    fn width(c: &Cell, res: &mut Resources, tree: &Tree) -> Unit {
        let text = c.key.map_or(0.0, |key| {
            label_size(
                res,
                tree.scale(),
                &LabelText::Client(TextSlot::new(key)),
                &[],
                Measure::line(u32::MAX),
            )
            .map_or(0.0, |s| s[0])
        });
        text + ICON
    }

    /// Lays the shown cells right to left ending at `right`, centred in
    /// `band` (`y`, `h`); returns the left edge.
    fn place_cells(
        &self,
        tree: &mut Tree,
        res: &mut Resources,
        right: Unit,
        band: [Unit; 2],
    ) -> Unit {
        let mut x = right;
        let shown: Vec<Cell> = self
            .cells
            .iter()
            .rev()
            .filter(|c| c.key.is_some())
            .copied()
            .collect();
        for c in shown {
            x = Self::place_cell(&c, tree, res, x, band);
        }
        x
    }

    /// One cell ending at `right`: the icon at the right, the count left
    /// of it; returns its left edge.
    fn place_cell(
        c: &Cell,
        tree: &mut Tree,
        res: &mut Resources,
        right: Unit,
        band: [Unit; 2],
    ) -> Unit {
        let [y, h] = band;
        let side = ICON.min(h);
        let w = Self::width(c, res, tree);
        let icon_x = right - side;
        put(
            tree,
            c.icon,
            Rect::new(icon_x, y + (h - side) / 2.0, side, side),
        );
        let left = right - w.max(side);
        put(
            tree,
            c.text,
            Rect::new(left, y, (icon_x - left).max(0.0), h),
        );
        left
    }

    /// The row's layout over a row `size` (row-relative): the gold at the
    /// right, `t` (the default text height) apart, the cells, the stat
    /// cell; returns the right edge left for the name.
    pub(super) fn place_row(
        &self,
        tree: &mut Tree,
        res: &mut Resources,
        gold: FrameId,
        size: [Unit; 2],
        t: Unit,
    ) -> Unit {
        let [w, h] = size;
        let [gw, gh] = GOLD_SIZE;
        put(tree, gold, Rect::new(w - gw, (h - gh) / 2.0, gw, gh));
        let right = w - gw - t;
        let right = self.place_cells(tree, res, right, [0.0, h]);
        if self.stat.key.is_some() {
            Self::place_cell(&self.stat, tree, res, right, [0.0, h])
        } else {
            right
        }
    }

    /// The detail's layout over its `size` (detail-relative), `g` half the text
    /// height: the gold and the cells in a right column at least [`COLUMN_MIN`]
    /// wide, the quantity box left of it (its rect answered when shown), the
    /// image at the left, the name right of it, the description under the
    /// taller band.
    pub(super) fn place_detail(
        &self,
        tree: &mut Tree,
        res: &mut Resources,
        frames: DetailFrames,
        size: [Unit; 2],
        g: Unit,
        quantity_shown: bool,
    ) -> Option<Rect> {
        let [w, h] = size;
        let [gw, gh] = GOLD_SIZE;
        // Gold top-right after `g`; the cells under it after `g`, the stat
        // cell left of them.
        put(tree, frames.total, Rect::new(w - gw, g, gw, gh));
        let cells_y = g + gh + g;
        let cells_left = self.place_cells(tree, res, w, [cells_y, ICON]);
        let left = if self.stat.key.is_some() {
            Self::place_cell(&self.stat, tree, res, cells_left, [cells_y, ICON])
        } else {
            cells_left
        };
        let cost = cells_y + ICON;
        let column = (w - left).max(COLUMN_MIN);
        let right = w - (column + g);
        let quantity = quantity_shown.then(|| {
            let band = cost.max(DETAIL_BAND);
            let [qw, qh] = QUANTITY_SIZE;
            Rect::new(right - qw, (band - qh) / 2.0, qw, qh)
        });
        let cost = cost.max(COST_MIN);
        let [iw, ih] = DETAIL_IMAGE;
        put(tree, frames.icon, Rect::new(0.0, 0.0, iw, ih));
        let name_x = iw + g;
        put(
            tree,
            frames.name,
            Rect::new(name_x, 0.0, (right - name_x).max(0.0), DETAIL_BAND),
        );
        let top = cost.max(DETAIL_BAND) + g;
        put(
            tree,
            frames.desc,
            Rect::new(0.0, top, w, (h - top).max(0.0)),
        );
        quantity
    }
}

/// The detail's base frames [`CraftParts::place_detail`] places (it answers
/// the quantity box's rect, whose parts `[VnQuantity]` places).
#[derive(Clone, Copy, Debug)]
pub(super) struct DetailFrames {
    /// The total.
    pub total: FrameId,
    /// The image.
    pub icon: FrameId,
    /// The name.
    pub name: FrameId,
    /// The description.
    pub desc: FrameId,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Identity but `0x26` ↔ `0x28`; past `0x29` no icon.
    #[test]
    fn material_cells_swap_two_elements() {
        assert_eq!(material_cell(0), Some(0));
        assert_eq!(material_cell(0x25), Some(0x25));
        assert_eq!(material_cell(0x26), Some(0x28));
        assert_eq!(material_cell(0x27), Some(0x27));
        assert_eq!(material_cell(0x28), Some(0x26));
        assert_eq!(material_cell(0x29), Some(0x29));
        assert_eq!(material_cell(0x2a), None);
    }
}
