//! A tab page: the page item frame a page control makes for every page
//! ([`PageItem`]) and its client ([`PageClient`]).

use super::WHITE;
use crate::game::skin;
use crate::game::{Blend, Control, DrawList, FrameView, Rect, Resources, Unit};

// ---- page item (a tab page) ---------------------------------------------------

/// The frame a page control makes for every page: it draws [`PAGE_ITEM_ART`] (a
/// 32 × 32 nine-slice) over the page, and has the client border
/// [`PAGE_ITEM_BORDER`], so the page's own frames sit inside it. One rule for
/// every tab page (the Hero window's, the Guild window's, storage's).
pub const PAGE_ITEM_ART: u32 = 134_720;
/// The page item's client border, top-down `[left, top, right, bottom]`.
pub const PAGE_ITEM_BORDER: [Unit; 4] = [8.0, 12.0, 8.0, 8.0];
/// The page's add item: every tab at layer −1, under the page items…
pub const PAGE_TAB_LAYER: i32 = -1;
/// …and the page's set active the active one at 1, over
/// its page's panel.
pub const PAGE_ACTIVE_TAB_LAYER: i32 = 1;

/// A tab's layer: [`PAGE_ACTIVE_TAB_LAYER`] when `active`, else
/// [`PAGE_TAB_LAYER`].
#[must_use]
pub const fn page_tab_layer(active: bool) -> i32 {
    if active {
        PAGE_ACTIVE_TAB_LAYER
    } else {
        PAGE_TAB_LAYER
    }
}

/// The client rect of a page item `w` × `h`, item-local
/// ([`PAGE_ITEM_BORDER`]).
#[must_use]
#[allow(clippy::many_single_char_names, reason = "the client's rect terms")]
pub fn page_item_client(w: Unit, h: Unit) -> Rect {
    let [l, t, r, b] = PAGE_ITEM_BORDER;
    Rect::new(l, t, (w - l - r).max(0.0), (h - t - b).max(0.0))
}

/// The page item: its panel ([`PAGE_ITEM_ART`]); the page's frames go in
/// a child at [`page_item_client`].
#[derive(Debug, Default)]
pub struct PageItem;

impl Control for PageItem {
    fn kind(&self) -> &'static str {
        "page_item"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        skin::nine_slice(
            out,
            res,
            PAGE_ITEM_ART,
            view.rect,
            view.scale,
            WHITE,
            Blend::Alpha,
        );
    }
}

/// A page item's client area: a frame that draws nothing and holds the
/// page's frames.
#[derive(Debug, Default)]
pub struct PageClient;

impl Control for PageClient {
    fn kind(&self) -> &'static str {
        "page_client"
    }

    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
}
