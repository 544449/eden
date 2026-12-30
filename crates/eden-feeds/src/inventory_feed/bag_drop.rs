//! An item dropped into a bag, the storage or material storage, from any
//! window: the whole stack moves at once; with Shift held at the release a
//! stack asks how many first (the move prompt, which keeps the place).
//!
//! The sends: all of the stack is `CtoS 114`, a part `CtoS 117`; a tab or a
//! bag's own button sends slot `0xff` for either, the server picks the slot.
//! Nothing is sent for the place the item already has. Material storage
//! takes an item into the slot of its own material wherever on the page or
//! its tab it was dropped, and no other item.

use eden_client::inventory::{BagId, BagSlot, ItemOrder, MATERIALS_SLOT};
use eden_client::qol::storage_move;
use eden_ui::game::Tree;
use eden_ui::game::inventory::storage::{StoragePlace, elements};

use super::InventoryHost;

/// The slot a drop on a tab or a bag's own button sends, for the whole stack
/// or a part: the server picks the slot.
const ANY_SLOT: usize = 0xff;

impl InventoryHost {
    /// Shift now, for the drop of the notify that follows.
    pub const fn set_shift(&mut self, held: bool) {
        self.storage_click.shift = held;
    }

    /// The place `item` takes when dropped on `slot` of `bag` (`None`: any):
    /// `None` without the bag, on the item's own place, and for an item
    /// material storage has no slot for.
    pub(super) fn bag_place(
        &self,
        item: u32,
        bag: BagSlot,
        slot: Option<usize>,
    ) -> Option<(BagId, u8)> {
        let player = self.store.player()?;
        let slot = if bag == BagSlot(MATERIALS_SLOT) {
            storage_move::element(self.store.item(item)?)
                .filter(|&e| elements::has_slot(usize::from(e)))?
        } else {
            u8::try_from(slot.unwrap_or(ANY_SLOT)).ok()?
        };
        let bag = player.bag_at(bag)?;
        let own = bag.items.get(usize::from(slot)) == Some(&Some(item));
        (!own).then_some((bag.id, slot))
    }

    /// `item` dropped on `slot` of `bag` (`None`: any slot of it): the whole
    /// stack moves, or the prompt opens. `true` when the bag takes it.
    pub(super) fn drop_in_bag(
        &mut self,
        tree: &mut Tree,
        item: u32,
        bag: BagSlot,
        slot: Option<usize>,
    ) -> bool {
        let Some((bag, slot)) = self.bag_place(item, bag, slot) else {
            return false;
        };
        let count = self.store.item(item).map_or(1, |i| i.quantity);
        if self.storage_click.shift && count > 1 {
            self.open_split(tree, item, Some((bag, slot)));
        } else {
            self.commands.push(ItemOrder::Move { item, bag, slot });
        }
        true
    }

    /// `item` dropped on a place of the storage window. With Shift a tab
    /// that takes it opens too.
    pub(super) fn drop_in_storage(&mut self, tree: &mut Tree, item: u32, to: StoragePlace) {
        let taken = self.drop_in_bag(tree, item, BagSlot(to.pane), to.slot);
        if taken && to.tab && self.storage_click.shift {
            if let Some(s) = self.storage.as_mut() {
                s.open_pane(tree, to.pane);
            }
            self.keep_storage_pane();
            self.refresh_storage(tree);
        }
    }

    /// The move prompt's OK over a place: `quantity` of `item` as the stack
    /// is now; nothing past its count or when it is there already.
    pub(super) fn move_part(&mut self, item: u32, quantity: u16, (bag, slot): (BagId, u8)) {
        let there = self.store.player().is_some_and(|inv| {
            let mut bags = inv.bags.iter();
            bags.any(|b| b.id == bag && b.items.get(usize::from(slot)) == Some(&Some(item)))
        });
        let Some(count) = self.store.item(item).map(|i| i.quantity) else {
            return;
        };
        if !there && (1..=count).contains(&quantity) {
            self.commands
                .push(storage_move::order(item, count, quantity, bag, slot));
        }
    }

    /// Material storage's slot that takes the dragged `item` at `point`:
    /// the item's own, anywhere on the shown page.
    pub(super) fn material_under(&self, tree: &Tree, item: u32, point: [f32; 2]) -> Option<usize> {
        let storage = self.storage.as_ref().filter(|_| self.storage_shown())?;
        storage.on_materials(tree, point).then_some(())?;
        let (_, slot) = self.bag_place(item, BagSlot(MATERIALS_SLOT), None)?;
        Some(usize::from(slot))
    }
}
