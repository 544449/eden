//! GWToolbox's Bonds widget on the HUD (`Widgets/BondsWidget.cpp`). The
//! rules are `eden_client::qol::bonds`'; this module draws what the
//! composition root hands it and reports the player's clicks.
//!
//! - [`BondsGrid`]: one frame beside the party window, a band per member
//!   bar and a skill icon per drawn bond; a press on a bond cell is kept
//!   for the host ([`BondsGrid::take_pressed`]).
//!
//! Source: behaviour transcribed from GWToolbox++ `BondsWidget.cpp`
//! (`origin/dev` `090f4ef59`).

use super::skillbar::slot::draw_skill_icon;
use super::{
    Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, Tree,
    Unit, skin,
};

/// One drawn bond: its row, its column and its icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BondIcon {
    /// The member's row.
    pub row: usize,
    /// The column.
    pub column: usize,
    /// The skill icon file id (`None`: the empty-skill art).
    pub icon: Option<u32>,
    /// The border cell (1: elite).
    pub border_cell: u32,
    /// `low_attribute_overlay` over the image, RGBA.
    pub overlay: Option<[u8; 4]>,
}

/// The grid's input for a frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BondsView {
    /// The grid's rect, frame units (the party bars' top to bottom).
    pub rect: Rect,
    /// Each member row's top and height, grid-relative (`None`: the row is
    /// not drawn, an ally's with `show_allies` off).
    pub rows: Vec<Option<[Unit; 2]>>,
    /// The cell side (a bar's height).
    pub cell: Unit,
    /// The drawn bonds.
    pub icons: Vec<BondIcon>,
    /// The rows' background, RGBA; `None`:
    /// `eden_client::qol::bonds::BACKGROUND`.
    pub background: Option<[u8; 4]>,
}

/// `BondsWidget::Draw`'s window.
#[derive(Debug, Default)]
pub(super) struct BondsFrame {
    view: BondsView,
    pressed: Option<(usize, usize)>,
}

impl BondsFrame {
    /// The cell under `local`, grid-relative.
    fn cell_at(&self, local: [Unit; 2]) -> Option<(usize, usize)> {
        let cell = self.view.cell;
        if cell <= 0.0 || local[0] < 0.0 {
            return None;
        }
        let row = self.view.rows.iter().position(|r| {
            r.is_some_and(|[top, h]| local[1] >= top && local[1] < top + h.min(cell))
        })?;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a non-negative column index"
        )]
        let column = (local[0] / cell).floor() as usize;
        Some((row, column))
    }
}

impl Control for BondsFrame {
    fn kind(&self) -> &'static str {
        "qol_bonds"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let cell = self.view.cell;
        // The background band per drawn row.
        for &[top, _] in self.view.rows.iter().flatten() {
            let band = Rect::new(r.x, r.y + top, r.w, cell);
            let bg = self
                .view
                .background
                .unwrap_or(eden_client::qol::bonds::BACKGROUND);
            skin::solid(out, band, view.scale, bg);
        }
        for i in &self.view.icons {
            let Some(Some([top, _])) = self.view.rows.get(i.row) else {
                continue;
            };
            #[allow(clippy::cast_precision_loss, reason = "a handful of columns")]
            let x = r.x + cell * i.column as Unit;
            let rect = Rect::new(x, r.y + top, cell, cell);
            draw_skill_icon(i.icon, i.border_cell, rect, [0xff; 4], out, res, view.scale);
            // `AddRectFilled(…, low_attribute_overlay)`.
            if let Some(colour) = i.overlay {
                skin::solid(out, rect, view.scale, colour);
            }
        }
        // The hover rectangle (`AddRect`, white), as four 1-unit edges.
        if let Some(p) = view.pointer
            && let Some((row, column)) = self.cell_at([p[0] - r.x, p[1] - r.y])
            && let Some(Some([top, _])) = self.view.rows.get(row)
        {
            #[allow(clippy::cast_precision_loss, reason = "a handful of columns")]
            let x = r.x + cell * column as Unit;
            let y = r.y + top;
            let colour = eden_client::qol::bonds::HOVER;
            for edge in [
                Rect::new(x, y, cell, 1.0),
                Rect::new(x, y + cell - 1.0, cell, 1.0),
                Rect::new(x, y, 1.0, cell),
                Rect::new(x + cell - 1.0, y, 1.0, cell),
            ] {
                skin::solid(out, edge, view.scale, colour);
            }
        }
    }

    /// A press on a drawn row's cell is kept for the host (`IsMouseClicked`
    /// over a bond's square: a drawn bond's drop, an empty one's cast).
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        if let FrameEvent::Press(local) = ev
            && let Some((row, column)) = self.cell_at(local)
            && local[0] < view.rect.w
        {
            self.pressed = Some((row, column));
        }
        None
    }
}

/// The Bonds widget's frame.
#[derive(Debug)]
pub struct BondsGrid {
    /// The frame.
    pub frame: FrameId,
}

impl BondsGrid {
    /// Opens the widget, named `QolBonds`.
    pub fn open(tree: &mut Tree) -> Self {
        let root = tree.root();
        let frame = tree.add(
            root,
            FrameSpec::new(
                Rect::new(0.0, 0.0, 0.0, 0.0),
                Box::new(BondsFrame::default()),
            ),
        );
        tree.set_identity(frame, None, Some("QolBonds"));
        Self { frame }
    }

    /// Shows `view`; the frame takes clicks only when `clickable`
    /// (`click_to_cast || click_to_drop`: GWToolbox's window lets clicks
    /// through otherwise).
    pub fn set(&self, tree: &mut Tree, view: BondsView, clickable: bool) {
        tree.set_rect(self.frame, view.rect);
        tree.set_mouse_enabled(self.frame, clickable);
        if let Some(c) = tree.control_mut::<BondsFrame>(self.frame) {
            c.view = view;
        }
    }

    /// The bond cell pressed since the last call: `(row, column)`.
    pub fn take_pressed(&self, tree: &mut Tree) -> Option<(usize, usize)> {
        tree.control_mut::<BondsFrame>(self.frame)
            .and_then(|c| c.pressed.take())
    }

    /// The view as set (a probe for tests and shots).
    pub fn view(&self, tree: &mut Tree) -> Option<BondsView> {
        tree.control_mut::<BondsFrame>(self.frame)
            .map(|c| c.view.clone())
    }

    /// Removes the frame.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}
