//! The map's context menu.

use crate::game::skills_window::menu::{MenuItem, MenuKind, MenuPopup};
use crate::game::skills_window::parts::ImageList;
use crate::game::{Control, DrawList, FrameId, FrameSpec, FrameView, Rect, Resources, Tree, Unit};
use eden_client::ui_strings::StringKey;

/// A zero-size frame the context menu drops from (the popup opens at its
/// rect's bottom-left).
#[derive(Debug)]
struct MenuAnchor;

impl Control for MenuAnchor {
    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
}

/// The map's context menu (**OURS**: GWToolbox's `WorldMapContextMenu`,
/// `WorldMapWidget.cpp:226-262`, opened by a right click): the Eden drop
/// menu ([`MenuPopup`], no icons) at the click.
#[derive(Debug)]
pub struct MapMenu {
    anchor: FrameId,
    popup: FrameId,
}

/// What an open [`MapMenu`] did since the last poll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapMenuPoll {
    /// Still open.
    Open,
    /// An entry was picked (its value); the menu is gone.
    Picked(u32),
    /// Closed without a pick (a click elsewhere, Escape).
    Closed,
}

impl MapMenu {
    /// Opens `entries` (`(value, text)`) at `at`, `map`-local and top-down;
    /// `None` with no entries.
    pub fn open(
        tree: &mut Tree,
        map: FrameId,
        at: [Unit; 2],
        entries: &[(u32, StringKey)],
    ) -> Option<Self> {
        let items: Vec<_> = entries.iter().map(|&(v, t)| (v, t, true)).collect();
        Self::open_items(tree, map, at, &items)
    }

    /// [`Self::open`] with each entry's enabled flag (`(value, text,
    /// enabled)`): a disabled row is drawn greyed and never picked
    /// GWToolbox's `TextColored` / `TextDisabled` lines).
    pub fn open_items(
        tree: &mut Tree,
        map: FrameId,
        at: [Unit; 2],
        entries: &[(u32, StringKey, bool)],
    ) -> Option<Self> {
        if entries.is_empty() {
            return None;
        }
        let anchor = tree.add(
            map,
            FrameSpec::new(Rect::new(at[0], at[1], 0.0, 0.0), Box::new(MenuAnchor)),
        );
        tree.set_mouse_enabled(anchor, false);
        let items = entries
            .iter()
            .map(|&(value, text, enabled)| MenuItem {
                value,
                icon: 0,
                text,
                enabled,
            })
            .collect();
        let icons = ImageList {
            file: 0,
            cell: [0, 0],
            sheet: [0, 0],
        };
        let popup =
            MenuPopup::new(MenuKind::MapMarker, anchor, items, icons, None).with_button(0.0);
        let size = popup.size();
        let Some(popup) = tree.open_popup(anchor, size, Box::new(popup)) else {
            tree.remove(anchor);
            return None;
        };
        Some(Self { anchor, popup })
    }

    /// Widens the menu to its widest entry once the texts landed (never
    /// below the drop menu's width; `MenuPopup::native_width`). Call each
    /// frame.
    pub fn fit_width(&self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let Some(w) = tree
            .control_mut::<MenuPopup>(self.popup)
            .and_then(|p| p.native_width(res, &scale))
        else {
            return;
        };
        if let Some(r) = tree.rect(self.popup)
            && w > r.w + Unit::EPSILON
        {
            tree.set_rect(self.popup, Rect::new(r.x, r.y, w, r.h));
        }
    }

    /// The pick, if any; a picked or closed menu removes itself.
    pub fn poll(&self, tree: &mut Tree) -> MapMenuPoll {
        let picked = tree
            .control_mut::<MenuPopup>(self.popup)
            .map(MenuPopup::take_picked);
        match picked {
            Some(None) => MapMenuPoll::Open,
            Some(Some(value)) => {
                self.close(tree);
                MapMenuPoll::Picked(value)
            }
            None => {
                self.close(tree);
                MapMenuPoll::Closed
            }
        }
    }

    /// Closes it.
    pub fn close(&self, tree: &mut Tree) {
        tree.close_popup(self.popup);
        tree.remove(self.anchor);
    }
}

#[cfg(test)]
mod map_menu_tests {
    use super::*;
    use crate::game::world_map::WorldMap;

    fn tree() -> Tree {
        crate::game::test_support::tree([1280, 800])
    }

    /// The marker menu drops from the click (its anchor's bottom-left), stays
    /// open until closed, and a close removes its anchor; no entries, no menu.
    #[test]
    fn the_map_menu_opens_at_the_click_and_cleans_up() {
        let mut tree = tree();
        let map = WorldMap::open_opaque(&mut tree);
        assert!(MapMenu::open(&mut tree, map.frame, [100.0, 120.0], &[]).is_none());
        let entries = [(0, StringKey::Id(1)), (1, StringKey::Id(2))];
        let menu = MapMenu::open(&mut tree, map.frame, [100.0, 120.0], &entries).expect("open");
        let base = tree.abs_rect(map.frame).expect("map");
        let popup = tree.abs_rect(menu.popup).expect("popup");
        assert_eq!([popup.x, popup.y], [base.x + 100.0, base.y + 120.0]);
        assert_eq!(menu.poll(&mut tree), MapMenuPoll::Open);
        tree.close_popup(menu.popup);
        assert_eq!(menu.poll(&mut tree), MapMenuPoll::Closed);
        assert!(tree.abs_rect(menu.anchor).is_none(), "the anchor went");
    }
}
