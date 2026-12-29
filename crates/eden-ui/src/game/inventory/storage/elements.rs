//! Material storage's page: the element bag
//! (page item `0xe`, bag slot 5) and its element slots.
//!
//! | Part | Here |
//! |---|---|
//! | a slot per element that has one in material storage, in element id order | [`cells`], [`has_slot`] |
//! | the page: 208 wide, three slots a row and 4 more in height | [`page_size`] |
//! | the slots: 60 × 16, 70 apart from x 4, rows 20 apart from 4 under the top | [`cell_rect`] |
//! | a slot: the count, right-aligned, [`COUNT_COLOUR`] with items else [`EMPTY_COLOUR`], and the element's image, `h × h` at the slot's right | [`ElementPage`] |
//! | the images: [`BACKGROUND`] whole under [`super::super::super::vendor::craft::MATERIAL_IMAGES`] cell `i` (`x = (i & 7) · 16`, `y = (i >> 3) · 16`); the count stands 3 lower and 23 narrower than its slot | [`COUNT_W`], [`COUNT_DOWN`] |
//!
//! The slots stand in the order of the element ids. The page draws the same
//! box behind them as a storage pane ([`page_box`]). While a material is
//! dragged over the page its own slot is lit: the bright images and a white
//! count.
//!
//! Eden's divergences, recorded: the dim images draw with a 0.8 tint (no
//! desaturation); the slot tips are `Pending`.

use super::super::super::skin;
use super::super::super::vendor::craft::MATERIAL_IMAGES;
use super::super::super::{
    Blend, Control, DrawList, FrameEvent, FrameView, Notify, Rect, Resources, Unit,
};
use super::super::{BagAction, BagView, DRAG_START, page_box};

/// The material elements.
const ELEMENTS: usize = 42;
/// The elements without a slot in material storage (their default's flag
/// `0x2`).
const NO_SLOT: [usize; 6] = [7, 28, 38, 39, 40, 41];
/// The slot background.
pub const BACKGROUND: u32 = 199_313;
/// The page's width.
pub const PAGE_W: Unit = 208.0;
/// Slots a row.
pub const COLUMNS: usize = 3;
/// A slot's size.
pub const CELL: [Unit; 2] = [60.0, 16.0];
/// Between slot origins: across, down.
pub const PITCH: [Unit; 2] = [70.0, 20.0];
/// The first slot's offset from the page's top-left.
pub const MARGIN: Unit = 4.0;
/// The count's width short of the slot's.
pub const COUNT_W: Unit = 23.0;
/// The count's drop.
pub const COUNT_DOWN: Unit = 3.0;
/// A count with items (`0xffffeab8`).
pub const COUNT_COLOUR: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// A count of none (`0xffa0a0a0`).
pub const EMPTY_COLOUR: [u8; 4] = [0xa0, 0xa0, 0xa0, 0xff];
/// The dim images' tint (0.8).
const DIM: [u8; 4] = [0xcc, 0xcc, 0xcc, 0xff];
/// The lit slot's count: white.
pub const LIT_COLOUR: [u8; 4] = [0xff; 4];
/// The bright images (1.25 times as bright): a quarter of the image added
/// over it.
const BRIGHT: [u8; 4] = [0x40, 0x40, 0x40, 0xff];
/// The coded string of a plain number.
pub const NUMBER: u32 = 4;

/// Whether `element` has a slot in material storage.
#[must_use]
pub fn has_slot(element: usize) -> bool {
    element < ELEMENTS && !NO_SLOT.contains(&element)
}

/// The elements with a slot, in the page's order: by element id.
#[must_use]
pub fn cells() -> Vec<usize> {
    (0..ELEMENTS).filter(|&e| has_slot(e)).collect()
}

/// The colour of a slot's count `n`.
#[must_use]
pub const fn count_colour(n: u16, lit: bool) -> [u8; 4] {
    if lit {
        LIT_COLOUR
    } else if n > 0 {
        COUNT_COLOUR
    } else {
        EMPTY_COLOUR
    }
}

/// The page's size for `n` slots.
#[must_use]
pub fn page_size(n: usize) -> [Unit; 2] {
    let rows = n.div_ceil(COLUMNS);
    let rows = u16::try_from(rows).map_or(Unit::MAX, Unit::from);
    [PAGE_W, rows * PITCH[1] + MARGIN]
}

/// Slot `k`'s rect in the page.
#[must_use]
pub fn cell_rect(k: usize) -> Rect {
    let [col, row] = [k.checked_rem(COLUMNS), k.checked_div(COLUMNS)].map(|v| {
        v.and_then(|v| u16::try_from(v).ok())
            .map_or(0.0, Unit::from)
    });
    Rect::new(
        MARGIN + col * PITCH[0],
        MARGIN + row * PITCH[1],
        CELL[0],
        CELL[1],
    )
}

/// The count's rect in slot rect `r`.
#[must_use]
pub fn count_rect(r: Rect) -> Rect {
    Rect::new(r.x, r.y + COUNT_DOWN, (r.w - COUNT_W).max(0.0), r.h)
}

/// The icon's rect in slot rect `r`: `h × h` at its right.
#[must_use]
pub fn icon_rect(r: Rect) -> Rect {
    Rect::new(r.x + r.w - r.h, r.y, r.h, r.h)
}

/// The page: the icons (the counts are child labels the window places).
#[derive(Debug)]
pub struct ElementPage {
    /// Per slot: the element and its count.
    pub(super) cells: Vec<(usize, u16)>,
    /// The page's size over its own: 1, or what the mobile page makes of it.
    pub(super) scale: f32,
    /// The element whose slot is lit: the dragged material's own.
    pub(super) lit: Option<usize>,
    /// The pending action (a drag's drop).
    pub(super) action: Option<BagAction>,
    /// A press on a slot with items: its element, where and the pointer
    /// since (absolute).
    press: Option<(usize, [Unit; 2], [Unit; 2])>,
}

impl Default for ElementPage {
    fn default() -> Self {
        Self {
            cells: Vec::new(),
            scale: 1.0,
            lit: None,
            action: None,
            press: None,
        }
    }
}

impl ElementPage {
    /// Slot `k`'s rect in the page at its scale.
    pub(super) fn cell_rect(&self, k: usize) -> Rect {
        let (r, s) = (cell_rect(k), self.scale);
        Rect::new(r.x * s, r.y * s, r.w * s, r.h * s)
    }

    /// The slots from the bag (slots by element).
    pub(super) fn set_bag(&mut self, bag: &BagView) {
        self.cells = cells()
            .into_iter()
            .map(|e| {
                let n = bag
                    .slots
                    .get(e)
                    .and_then(Option::as_ref)
                    .map_or(0, |i| i.quantity);
                (e, n)
            })
            .collect();
    }

    /// The element whose slot is under `local` (page-local).
    #[must_use]
    pub fn element_at(&self, local: [Unit; 2]) -> Option<usize> {
        self.element_cell(local).map(|(element, _)| element)
    }

    /// The element whose slot is under `local` and the slot's
    /// page-local rect.
    #[must_use]
    pub fn element_cell(&self, local: [Unit; 2]) -> Option<(usize, Rect)> {
        self.cells
            .iter()
            .enumerate()
            .find(|(k, _)| self.cell_rect(*k).hit(local))
            .map(|(k, c)| (c.0, self.cell_rect(k)))
    }
}

impl Control for ElementPage {
    fn kind(&self) -> &'static str {
        "storage_elements"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        page_box(r, view, out, res);
        for (k, &(element, n)) in self.cells.iter().enumerate() {
            let at = icon_rect(self.cell_rect(k)).translate([r.x, r.y]);
            let cell = skin::ImageCell {
                index: u32::try_from(element).unwrap_or(0),
                cell: MATERIAL_IMAGES.cell,
                sheet: MATERIAL_IMAGES.sheet,
            };
            let mut images = |tint, blend| {
                skin::image(out, res, BACKGROUND, None, at, view.scale, tint, blend);
                let file = MATERIAL_IMAGES.file;
                skin::image(out, res, file, Some(cell), at, view.scale, tint, blend);
            };
            let lit = self.lit == Some(element);
            images(if n == 0 && !lit { DIM } else { [0xff; 4] }, Blend::Alpha);
            if lit {
                images(BRIGHT, Blend::AddAlpha);
            }
        }
    }

    /// A press on a slot with items may become a drag; its release past
    /// [`DRAG_START`] drops the stack where the pointer is.
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Press(local) => {
                let abs = [view.rect.x + local[0], view.rect.y + local[1]];
                self.press = self
                    .element_at(local)
                    .filter(|&e| self.cells.iter().any(|c| c.0 == e && c.1 > 0))
                    .map(|e| (e, abs, abs));
                None
            }
            FrameEvent::Drag(abs) => {
                if let Some(p) = self.press.as_mut() {
                    p.2 = abs;
                }
                None
            }
            FrameEvent::Release { .. } => {
                let (element, from, to) = self.press.take()?;
                let travel = (to[0] - from[0]).hypot(to[1] - from[1]);
                // A press released before a drag is a click.
                self.action = Some(if travel >= DRAG_START {
                    BagAction::Drop(element, to)
                } else {
                    BagAction::Click(element)
                });
                Some(Notify::Activated(view.id))
            }
            FrameEvent::Enter | FrameEvent::Leave => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 36 slots by element id, the elements without a slot left out: the
    /// client's page, row by row. **Fails if** another order is used.
    #[test]
    fn cells_follow_the_element_ids() {
        assert_eq!(
            cells(),
            [
                0, 1, 2, 3, 4, 5, 6, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,
                24, 25, 26, 27, 29, 30, 31, 32, 33, 34, 35, 36, 37
            ]
        );
    }

    /// The box lies under the slots over the whole page, 4 units outside
    /// them, at the smallest and the largest interface size; the lit slot's
    /// images are drawn once more, added. **Fails if** the box is missing or
    /// over the slots, or no slot is brightened.
    #[test]
    fn the_page_draws_its_box_and_the_lit_slot() {
        use crate::game::skills_window::parts::BOX_ART;
        use crate::game::{ScaleInputs, Tree, UiScale, UiScaleLevel};

        let mut res = crate::game::test_support::resources();
        for file_id in [BOX_ART, BACKGROUND, MATERIAL_IMAGES.file] {
            res.insert_image(crate::game::ui_art::UiImage {
                file_id,
                width: 32,
                height: 32,
                rgba: vec![0xff; 32 * 32 * 4].into(),
            });
        }
        let mut page = ElementPage::default();
        page.set_bag(&BagView::default());
        page.lit = Some(11);
        for level in [UiScaleLevel::Small, UiScaleLevel::Level4] {
            let heights = res.heights(0);
            let scale = UiScale::new(ScaleInputs::desktop(level), &heights, [1600, 1200]);
            let mut tree = Tree::new(scale);
            let root = tree.root();
            let id = tree.add(
                root,
                crate::game::FrameSpec::new(Rect::default(), Box::new(ElementPage::default())),
            );
            let at = Rect::new(20.0, 20.0, 208.0, 244.0);
            let mut out = DrawList::new(scale.to_device(at));
            page.draw(&FrameView::new(id, at, &scale), &mut out, &mut res);
            let art = res.image(BOX_ART).expect("art").0.texture_id();
            let draws = out.into_draws();
            let first = draws.first().expect("the box");
            assert_eq!(first.mesh.texture_id, art, "under the slots");
            let bounds = first.mesh.calc_bounds();
            let whole = scale.to_device(at);
            assert!((bounds.min.x - whole.x).abs() < 1.0, "{bounds:?} {whole:?}");
            assert!(
                (bounds.max.y - whole.y - whole.h).abs() < 1.0,
                "{bounds:?} {whole:?}"
            );
            let added = draws.iter().filter(|d| d.blend == Blend::AddAlpha);
            assert_eq!(added.count(), 2, "the lit slot's two images");
        }
    }

    /// `{208, ⌊(n + 2) / 3⌋ · 20 + 4}`; slots 70 apart, rows 20.
    #[test]
    fn page_and_slot_geometry() {
        assert_eq!(page_size(36), [208.0, 244.0]);
        assert_eq!(page_size(4), [208.0, 44.0]);
        assert_eq!(cell_rect(0), Rect::new(4.0, 4.0, 60.0, 16.0));
        assert_eq!(cell_rect(4), Rect::new(74.0, 24.0, 60.0, 16.0));
        let r = cell_rect(0);
        assert_eq!(icon_rect(r), Rect::new(48.0, 4.0, 16.0, 16.0));
        assert_eq!(count_rect(r), Rect::new(4.0, 7.0, 37.0, 16.0));
    }
}
