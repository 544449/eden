//! A container book's window (books of
//! [`eden_client::book::Kind::Container`]): a captioned window titled with
//! the book's name, its backdrop, and its pages as item cells three across.
//!
//! - [`ContainerWindow`]: the container book: a window with a caption and close box, titled with
//!   the book's coded name; native client size [`CLIENT`].
//! - [`BACKDROP_ART`]: an image `256 × 256` from the top half of its `256 × 512` texture, filling
//!   the client.
//! - The cells: pages `1 ..` the page count, centred, three to a row from the top, [`CELL`] each.
//! - [`SLOT_ART`]: a cell's slot image ([`CELL`], the whole texture).
//! - A cell's picture: the page item's icon ([`eden_client::book::container_picture`]) filling the
//!   cell; a page not in the book greyed (saturation `0.3`, lightness `0.8`) at half opacity.
//! - [`ContainerCell::tip`]: a cell's tip: the page's first text when the page is in the book, else
//!   the coded name of a carried item of the page's model, else none.
//! - A cell's drag: a page in the book pressed and moved more than [`DRAG_START`] drags out with
//!   its picture; let go over a bag slot, the host orders the page out to it (`CtoS 103`
//!   `{book item, page − 1, bag, slot}`).
//!
//! **Not built**: the item's own tip where its coded name is missing.

use eden_client::ui_art::ItemDye;
use eden_client::ui_strings::StringKey;

use super::super::inventory::DRAG_START;
use super::super::layout_engine::{FrameMargins, MarginParams};
use super::super::text::LabelText;
use super::super::widgets::tooltip::draw_line_tip;
use super::super::widgets::window_frame::{Window, add_window, client_border, style};
use super::super::window_styles::WindowKind;
use super::super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Nonclient, Notify, Rect,
    Resources, TextSource, Tree, Unit,
};
use super::{BookNotify, WINDOW_CODE, WINDOW_NAME};

/// The window's style: caption and close box.
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA;
/// The client area.
pub const CLIENT: [Unit; 2] = [256.0, 256.0];
/// The backdrop (`256 × 512`; its top half drawn).
pub const BACKDROP_ART: u32 = 332_773;
/// The backdrop's texture share drawn.
pub const BACKDROP_UV: [f32; 4] = [0.0, 0.0, 1.0, 0.5];
/// A cell's slot.
pub const SLOT_ART: u32 = 332_775;
/// A cell.
pub const CELL: [Unit; 2] = [64.0, 64.0];
/// Cells to a row.
pub const COLUMNS: usize = 3;

/// One page's cell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContainerCell {
    /// Its page.
    pub page: u32,
    /// The page item's model file (its picture).
    pub icon: Option<u32>,
    /// In the book.
    pub owned: bool,
    /// Its tip: the page's title when in the book, else a carried page
    /// item's name; `None`: no tip.
    pub tip: Option<StringKey>,
}

/// What the window shows.
#[derive(Clone, Debug)]
pub struct ContainerModel {
    /// The book's name.
    pub title: LabelText,
    /// Pages `1 ..`.
    pub cells: Vec<ContainerCell>,
}

/// The backdrop.
#[derive(Debug)]
struct Backdrop;

impl Control for Backdrop {
    fn kind(&self) -> &'static str {
        "book_container_backdrop"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if let Some((tex, _)) = res.image(BACKDROP_ART) {
            let r = view.scale.to_device(view.rect);
            out.push_quad(r, BACKDROP_UV, tex, [255; 4], Blend::Alpha);
        }
    }
}

/// A page's cell: its slot, then its picture; an owned page drags out.
#[derive(Debug)]
struct Cell {
    content: ContainerCell,
    /// The press and the pointer since (absolute).
    press: Option<([Unit; 2], [Unit; 2])>,
    /// The press moved past [`DRAG_START`] on a page in the book.
    dragging: bool,
    /// Where a drag was let go, until the host takes it.
    drop: Option<[Unit; 2]>,
}

impl Control for Cell {
    fn kind(&self) -> &'static str {
        "book_container_cell"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.scale.to_device(view.rect);
        if let Some((tex, _)) = res.image(SLOT_ART) {
            out.push_quad(r, [0.0, 0.0, 1.0, 1.0], tex, [255; 4], Blend::Alpha);
        }
        if let Some(file) = self.content.icon {
            let (icon, alpha) = if self.content.owned {
                (res.item_icon(file, ItemDye::default()), 255)
            } else {
                (res.item_icon_greyed(file), 128)
            };
            if let Some((tex, _)) = icon {
                out.push_quad(
                    r,
                    [0.0, 0.0, 1.0, 1.0],
                    tex,
                    [255, 255, 255, alpha],
                    Blend::Alpha,
                );
            }
        }
        if let Some(key) = self.content.tip.filter(|_| view.hovered && !self.dragging) {
            draw_line_tip(out, res, view.scale, view.rect, &[key]);
        }
    }

    /// A press on a page in the book becomes a drag past [`DRAG_START`];
    /// let go, it drops where the pointer is.
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Press(local) => {
                let abs = [view.rect.x + local[0], view.rect.y + local[1]];
                self.press = Some((abs, abs));
                self.dragging = false;
                None
            }
            FrameEvent::Drag(abs) => {
                if let Some(p) = self.press.as_mut() {
                    p.1 = abs;
                    self.dragging |= self.content.owned
                        && (abs[0] - p.0[0]).hypot(abs[1] - p.0[1]) >= DRAG_START;
                }
                None
            }
            FrameEvent::Release { .. } => {
                let (_, to) = self.press.take()?;
                std::mem::take(&mut self.dragging).then(|| {
                    self.drop = Some(to);
                    Notify::Activated(view.id)
                })
            }
            FrameEvent::Enter | FrameEvent::Leave => None,
        }
    }
}

/// The open container's frames.
#[derive(Debug)]
pub struct ContainerWindow {
    /// The window.
    pub window: FrameId,
    backdrop: FrameId,
    cells: Vec<FrameId>,
    tips: Vec<Option<StringKey>>,
}

impl ContainerWindow {
    /// The window at the screen's middle, showing `model`.
    pub fn open(tree: &mut Tree, model: &ContainerModel) -> Self {
        let [left, top, right, below] = client_border(WINDOW_STYLE);
        let size = [CLIENT[0] + left + right, CLIENT[1] + top + below];
        let screen = tree.rect(tree.root()).unwrap_or_default();
        let rect = Rect::new(
            ((screen.w - size[0]) * 0.5).trunc(),
            ((screen.h - size[1]) * 0.5).trunc(),
            size[0],
            size[1],
        );
        let window = add_window(
            tree,
            rect,
            Box::new(Window::new(
                model.title.clone(),
                TextSource::Runtime,
                WINDOW_STYLE,
                [0; 4],
            )),
            Nonclient::new(
                Rect::new(0.0, 0.0, 0.0, top),
                WindowKind::Style(WINDOW_STYLE),
                size,
            ),
            Some(WINDOW_CODE),
            WINDOW_NAME,
        );
        let backdrop = tree.add(window, FrameSpec::new(Rect::default(), Box::new(Backdrop)));
        tree.set_mouse_enabled(backdrop, false);
        let cells = model
            .cells
            .iter()
            .map(|c| {
                tree.add(
                    window,
                    FrameSpec::new(
                        Rect::default(),
                        Box::new(Cell {
                            content: c.clone(),
                            press: None,
                            dragging: false,
                            drop: None,
                        }),
                    ),
                )
            })
            .collect();
        tree.raise_top_level(window);
        let out = Self {
            window,
            backdrop,
            cells,
            tips: model.cells.iter().map(|c| c.tip).collect(),
        };
        out.layout(tree);
        out
    }

    /// The backdrop filling the client; the cells three across from the
    /// top, centred in it.
    pub fn layout(&self, tree: &mut Tree) {
        let [left, top, ..] = client_border(WINDOW_STYLE);
        let put = |tree: &mut Tree, f: FrameId, r: Rect| {
            if tree.rect(f) != Some(r) {
                tree.set_rect(f, r);
            }
        };
        put(
            tree,
            self.backdrop,
            Rect::new(left, top, CLIENT[0], CLIENT[1]),
        );
        let rows = self.cells.len().div_ceil(COLUMNS);
        let grid = [
            CELL[0] * Unit::from(u8::try_from(COLUMNS).unwrap_or(u8::MAX)),
            CELL[1] * Unit::from(u16::try_from(rows).unwrap_or(u16::MAX)),
        ];
        let mut m = FrameMargins::new(CLIENT);
        let at = m.place(0x2, MarginParams::NATIVE, |_| grid);
        for (i, f) in self.cells.iter().enumerate() {
            #[allow(
                clippy::integer_division,
                reason = "whole columns and rows of the grid"
            )]
            let (col, row) = (i % COLUMNS, i / COLUMNS);
            let r = Rect::new(
                left + at.x + CELL[0] * Unit::from(u8::try_from(col).unwrap_or(0)),
                top + at.y + CELL[1] * Unit::from(u16::try_from(row).unwrap_or(u16::MAX)),
                CELL[0],
                CELL[1],
            );
            put(tree, *f, r);
        }
    }

    /// Cell `i`'s tip (a probe).
    #[must_use]
    pub fn tip(&self, i: usize) -> Option<StringKey> {
        self.tips.get(i).copied().flatten()
    }

    /// The cells' frames (a probe).
    #[must_use]
    pub fn cells(&self) -> &[FrameId] {
        &self.cells
    }

    /// `f` is one of the window's cells.
    #[must_use]
    pub fn holds_cell(&self, f: FrameId) -> bool {
        self.cells.contains(&f)
    }

    /// The page dragged now and its picture's file.
    #[must_use]
    pub fn dragged(&self, tree: &mut Tree) -> Option<(u32, Option<u32>)> {
        self.cells.iter().find_map(|&f| {
            let c = tree.control_mut::<Cell>(f)?;
            c.dragging.then_some((c.content.page, c.content.icon))
        })
    }

    /// The page cell `f` dropped and where (absolute), taken once.
    pub fn take_drop(&self, tree: &mut Tree, f: FrameId) -> Option<(u32, [Unit; 2])> {
        if !self.cells.contains(&f) {
            return None;
        }
        let c = tree.control_mut::<Cell>(f)?;
        Some((c.content.page, c.drop.take()?))
    }

    /// A notify for the window: its close box closes it.
    #[must_use]
    pub fn notify(&self, n: Notify) -> BookNotify {
        match n {
            Notify::CloseClicked(id) if id == self.window => BookNotify::Close,
            _ => BookNotify::Pass,
        }
    }

    /// The window removed.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
