//! The desktop's unclaimed items dialog ([`UnclaimedWindow`]): shown on each
//! map while the unclaimed bag holds an item; Accept All orders the move-all on
//! that bag; the last item leaving the bag closes it, as does a loading screen.
//! Its slots' items drag out to wherever a bag page's item would drop
//! (`drop_item`) and show the item tip; the slots take no drop. The mobile
//! interface has its own page (`mobile`).

use eden_client::inventory::BagSlot;
use eden_client::ui_forms::UiForms;
use eden_ui::game::inventory::storage::UNCLAIMED_SLOT;
use eden_ui::game::inventory::unclaimed::{UnclaimedNotify, UnclaimedWindow};
use eden_ui::game::{FrameId, Notify, Tree};

use super::InventoryHost;

/// The dialog and the map's one look at the bag.
#[derive(Debug, Default)]
pub(super) struct Unclaimed {
    /// The open dialog.
    window: Option<UnclaimedWindow>,
    /// The bag was looked at since the last loading screen.
    looked: bool,
}

impl InventoryHost {
    /// Each frame on the desktop interface: the dialog shows once per map
    /// when the unclaimed bag holds an item, follows the bag, and closes
    /// when it empties or the map goes.
    pub fn unclaimed_frame(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        if tree.is_mobile() || self.storage_click.outpost.is_none() {
            self.unclaimed.looked = false;
            self.close_unclaimed(tree);
            return;
        }
        if !std::mem::replace(&mut self.unclaimed.looked, true) && self.has_unclaimed() {
            let view = self.unclaimed_bag();
            self.unclaimed.window = Some(UnclaimedWindow::open(tree, forms, &view));
        }
        if self.unclaimed.window.is_none() {
            return;
        }
        if self.has_unclaimed() {
            let view = self.unclaimed_bag();
            if let Some(w) = self.unclaimed.window.as_mut() {
                w.update(tree, &view);
            }
        } else {
            self.close_unclaimed(tree);
        }
    }

    /// The unclaimed bag's slots.
    fn unclaimed_bag(&self) -> eden_ui::game::inventory::BagView {
        self.bag_view(BagSlot(UNCLAIMED_SLOT)).unwrap_or_default()
    }

    /// The dialog's Accept All (the move-all order) and its slots' drops
    /// (the target's drop, as a bag page's item dropped there); `None` when
    /// `n` was the dialog's.
    pub(super) fn unclaimed_notify(
        &mut self,
        tree: &mut Tree,
        forms: Option<&UiForms>,
        n: Notify,
    ) -> Option<Notify> {
        match self.unclaimed.window.as_ref().map(|w| w.notify(tree, n)) {
            Some(UnclaimedNotify::AcceptAll) => {
                if let Some(order) = self.take_all() {
                    self.commands.push(order);
                }
                None
            }
            Some(UnclaimedNotify::Drop { slot, point }) => {
                if let Some(item) = self.unclaimed_item(slot) {
                    self.drop_item(tree, forms, item, point);
                }
                None
            }
            Some(UnclaimedNotify::Consumed) => None,
            Some(UnclaimedNotify::Pass(_)) | None => Some(n),
        }
    }

    /// The unclaimed bag's item at `slot`.
    pub(super) fn unclaimed_item(&self, slot: usize) -> Option<u32> {
        (*self.store.bag_items(BagSlot(UNCLAIMED_SLOT))?.get(slot)?).filter(|&id| id != 0)
    }

    /// The dialog's slot page, while it shows.
    pub(super) fn unclaimed_page(&self) -> Option<FrameId> {
        self.unclaimed.window.as_ref().map(UnclaimedWindow::page)
    }

    /// The dialog's occupied slot under the pointer: its item and absolute
    /// rect (the item tip).
    pub(super) fn unclaimed_hovered(&self, tree: &mut Tree) -> Option<(u32, eden_ui::game::Rect)> {
        let (slot, rect) = self.unclaimed.window.as_ref()?.hovered_slot(tree)?;
        Some((self.unclaimed_item(slot)?, rect))
    }

    /// The dialog's close box: `true` when `frame` is it (closed).
    pub(super) fn unclaimed_close_clicked(&mut self, tree: &mut Tree, frame: FrameId) -> bool {
        if self
            .unclaimed
            .window
            .as_ref()
            .is_some_and(|w| w.window == frame)
        {
            self.close_unclaimed(tree);
            return true;
        }
        false
    }

    /// Closes the dialog.
    pub(super) fn close_unclaimed(&mut self, tree: &mut Tree) {
        if let Some(w) = self.unclaimed.window.take() {
            w.close(tree);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, reason = "test assertions")]

    use eden_client::game_order::GameOrder;
    use eden_client::inventory::{BagId, InventoryUpdate, ItemOrder, bag_type};
    use eden_ui::game::{FaceHeights, Resources, ScaleInputs, UiScale, UiScaleLevel};

    use super::*;

    fn tree() -> Tree {
        let res = Resources::synthetic(FaceHeights {
            per_step: vec![12, 14, 16, 22, 26],
            base: 12,
        });
        Tree::new(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &res.heights(0),
            [1280, 800],
        ))
    }

    /// An **invented** unclaimed bag id.
    const BAG: BagId = BagId(0x77);

    /// A desktop host on a map with `items` in the unclaimed bag.
    fn host(tree: &mut Tree) -> (InventoryHost, Vec<u32>) {
        let mut host = InventoryHost::default();
        let ids = host.shot_item_tips(tree, None);
        host.close_all(tree);
        host.store.apply(InventoryUpdate::AddBag {
            inventory: 1,
            bag_type: bag_type::UNCLAIMED,
            index: 0,
            bag: BAG,
            slots: 12,
            item: 0,
        });
        for (slot, &item) in (0u8..).zip(ids.iter().take(2)) {
            host.store.apply(InventoryUpdate::Place {
                inventory: 1,
                item,
                bag: BAG,
                slot,
            });
        }
        (host, ids)
    }

    /// On the map's first frame the dialog shows over the unclaimed bag, once;
    /// Accept All orders the move-all on it; the last item leaving closes it
    /// and it stays closed on that map; a loading screen lets the next map look
    /// again. None on the mobile interface. Fails if it reopens after the close
    /// box, or stays open on an empty bag.
    #[test]
    fn the_dialog_shows_once_per_map_while_items_wait() {
        let mut tree = tree();
        let (mut host, ids) = host(&mut tree);
        host.unclaimed_frame(&mut tree, None);
        assert!(host.unclaimed.window.is_none(), "no map yet");
        host.set_click_context(Some(true), false);
        host.unclaimed_frame(&mut tree, None);
        let w = host.unclaimed.window.as_ref().expect("shown");
        let (window, accept) = (w.window, w.accept());
        assert_eq!(
            host.unclaimed_notify(&mut tree, None, Notify::Activated(accept)),
            None
        );
        assert_eq!(
            host.take_commands(),
            vec![ItemOrder::Game(GameOrder::MoveAll { bag: BAG.0 })]
        );
        assert!(host.close_clicked(&mut tree, window));
        host.unclaimed_frame(&mut tree, None);
        assert!(host.unclaimed.window.is_none(), "once per map");
        host.set_click_context(None, false);
        host.unclaimed_frame(&mut tree, None);
        host.set_click_context(Some(false), false);
        host.unclaimed_frame(&mut tree, None);
        assert!(host.unclaimed.window.is_some(), "the next map looks again");
        for &item in ids.iter().take(2) {
            host.store
                .apply(InventoryUpdate::Remove { inventory: 1, item });
        }
        host.unclaimed_frame(&mut tree, None);
        assert!(host.unclaimed.window.is_none(), "the bag emptied");
        tree.set_mobile_places(&[]);
        let (mut mobile, _) = self::host(&mut tree);
        mobile.set_click_context(Some(true), false);
        mobile.unclaimed_frame(&mut tree, None);
        assert!(mobile.unclaimed.window.is_none(), "the mobile page instead");
    }

    fn press(tree: &mut Tree, p: [f32; 2], pressed: bool) -> Vec<Notify> {
        tree.input(eden_ui::game::GameInput::PointerButton {
            pos: p,
            primary: true,
            pressed,
        })
    }

    /// A slot's item dragged onto an empty bag slot of the Inventory Bags
    /// window: the move order into that slot (the bag slot's drop);
    /// hovered, the slot shows its item's tip. Fails if the dialog's drop is
    /// left unhandled.
    #[test]
    fn an_unclaimed_item_drags_into_a_bag_slot() {
        let mut tree = tree();
        let (mut host, ids) = host(&mut tree);
        host.set_click_context(Some(true), false);
        host.toggle(&mut tree);
        host.unclaimed_frame(&mut tree, None);
        let page = host.unclaimed_page().expect("shown");
        let at = tree.abs_rect(page).expect("placed");
        let slot0 = eden_ui::game::inventory::unclaimed::slot_rect(0);
        let margin = eden_ui::game::inventory::SLOT_MARGIN;
        let from = [
            at.x + margin + slot0.x + slot0.w * 0.5,
            at.y + margin + slot0.y + slot0.h * 0.5,
        ];
        tree.input(eden_ui::game::GameInput::PointerMoved(from));
        assert_eq!(
            host.hovered_item(&mut tree).map(|(item, _)| item),
            Some(ids[0]),
            "the tip's item"
        );
        // An empty slot of the bags window.
        let bag_page = host.window.as_ref().expect("bags open").pages()[0];
        let bags = tree.abs_rect(bag_page).expect("placed");
        let mut target = None;
        let mut y = bags.y;
        while target.is_none() && y < bags.y + bags.h {
            let mut x = bags.x;
            while target.is_none() && x < bags.x + bags.w {
                let under = host
                    .window
                    .as_ref()
                    .and_then(|w| w.slot_under(&mut tree, [x, y]));
                if let Some((bag, slot)) = under
                    && host.item_at(bag, slot).is_none()
                {
                    target = Some(([x + 10.0, y + 10.0], bag, slot));
                }
                x += 4.0;
            }
            y += 4.0;
        }
        let (to, bag, slot) = target.expect("an empty bag slot");
        let expected_bag = host
            .store
            .player()
            .and_then(|p| p.bag_at(*host.pages.get(bag)?))
            .map(|b| b.id)
            .expect("the bag");
        press(&mut tree, from, true);
        tree.input(eden_ui::game::GameInput::PointerMoved(to));
        for n in press(&mut tree, to, false) {
            let _ = host.on_notify(&mut tree, None, n);
        }
        assert!(
            host.take_commands().contains(&ItemOrder::Move {
                item: ids[0],
                bag: expected_bag,
                slot: u8::try_from(slot).expect("slot"),
            }),
            "the move into the bag slot"
        );
    }
}
