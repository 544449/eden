//! Where a dragged item lands.

use eden_client::inventory::tools;
use eden_client::inventory::{BagId, BagSlot, ItemOrder};
use eden_client::ui_forms::UiForms;
use eden_ui::game::Tree;
use eden_ui::game::inventory::SlotItem;

use super::InventoryHost;

impl InventoryHost {
    /// The bag and slot under `point` (absolute): an Inventory Bags page,
    /// the docked bag, or the storage pane shown.
    pub fn bag_slot_under(&self, tree: &mut Tree, point: [f32; 2]) -> Option<(BagId, u8)> {
        let slot_of = |b: Option<BagSlot>, slot: usize| {
            let bag = self.store.player()?.bag_at(b?)?.id;
            Some((bag, u8::try_from(slot).ok()?))
        };
        if let Some((page, slot)) = self.window.as_ref().and_then(|w| w.slot_under(tree, point)) {
            return slot_of(self.pages.get(page).copied(), slot);
        }
        let docked = self
            .equip
            .as_ref()
            .and_then(|e| e.docked_under(tree, point));
        if let Some((bag, slot)) = docked {
            return slot_of(u8::try_from(bag).ok().map(BagSlot), slot);
        }
        let storage = self.storage.as_ref().filter(|_| self.storage_shown());
        let (pane, slot) = storage.and_then(|s| s.active_pane().zip(s.slot_under(tree, point)))?;
        slot_of(Some(BagSlot(pane)), slot)
    }

    /// A book container's page dragged now, by its picture's model file.
    pub fn set_book_drag(&mut self, file: Option<u32>) {
        self.book_drag = file.map(|file_id| SlotItem {
            file_id,
            quantity: 1,
            flags: 0,
            color: 0,
            material: 0,
            highlight: None,
            rarity_border: false,
        });
    }

    /// An item dragged out of a window and dropped at `point`: where it
    /// lands decides the order — the Inventory dialog's trash: the destroy
    /// prompt (the item destroy); a bag slot, the docked bag, a storage
    /// page or a storage tab: `CtoS 114`; my trade cart: an offer
    /// (the trade offer item); an equip slot: equip (the equip order).
    pub(super) fn drop_item(
        &mut self,
        tree: &mut Tree,
        forms: Option<&UiForms>,
        item: u32,
        point: [f32; 2],
    ) {
        if self.dye_window_drop(tree, item, point) {
            return;
        }
        if self
            .equip
            .as_ref()
            .is_some_and(|e| e.trash_under(tree, point))
        {
            self.ask_destroy(tree, item);
            return;
        }
        if let Some((to_bag, to_slot)) =
            self.window.as_ref().and_then(|w| w.slot_under(tree, point))
        {
            if let Some(&bag) = self.pages.get(to_bag) {
                self.drop_in_bag(tree, item, bag, Some(to_slot));
            }
            return;
        }
        let docked = self
            .equip
            .as_ref()
            .and_then(|e| e.docked_under(tree, point));
        if let Some((bag, to_slot)) = docked
            && let Ok(bag) = u8::try_from(bag)
        {
            self.drop_in_bag(tree, item, BagSlot(bag), Some(to_slot));
            return;
        }
        // Nothing goes into the unclaimed items.
        let storage = self.storage.as_ref().filter(|_| self.storage_shown());
        if let Some(to) = storage.and_then(|s| s.place_under(tree, point)) {
            self.drop_in_storage(tree, item, to);
            return;
        }
        // A bag's own slot in the strip: any slot of that bag. A bag dropped
        // there is not taken.
        let strip = self
            .equip
            .as_ref()
            .and_then(|e| e.strip_bag_under(tree, point))
            .and_then(|bag| u8::try_from(bag).ok())
            .map(BagSlot);
        let is_bag = self
            .store
            .item(item)
            .is_some_and(|i| i.data.item_type == tools::BAG_TYPE);
        if let Some(bag) = strip.filter(|_| !is_bag) {
            self.drop_in_bag(tree, item, bag, None);
            return;
        }
        if self
            .trade
            .as_ref()
            .is_some_and(|t| t.cart_under(tree, point))
        {
            self.offer(tree, item);
            return;
        }
        let equip_slot = self.equip.as_ref().and_then(|e| e.slot_under(tree, point));
        let on_equip = equip_slot.is_some();
        // A dye on a worn piece: the slot's dye test (`dye`; a hero's piece
        // is not the controlled agent's and is refused there).
        let worn = equip_slot.and_then(|s| self.shown_equipped()?.get(s).copied().flatten());
        if worn.is_some() && self.dye_drop(tree, forms, item, worn) {
            return;
        }
        if on_equip && tools::can_equip(&self.store, item) {
            // The equip order `(item, agent)`: a hero's pane equips the
            // hero (`CtoS 49`).
            self.commands.push(match self.posse_hero() {
                Some(agent) => ItemOrder::EquipHero { agent, item },
                None => ItemOrder::Equip { item },
            });
            return;
        }
        // Over another frame: the weapon bar may take it (`world_ui::hud`).
        if tree.frame_under(point) && tools::takes_weapon_slot(&self.store, item) {
            self.weapon_drops.push((item, point));
            return;
        }
        // Over the world: the ground drop.
        if !tree.frame_under(point)
            && let Some(it) = self.store.item(item)
        {
            let facts = (item, it.data.flags, it.quantity);
            let trading = self.trade.is_some();
            self.ground
                .release(tree, facts, trading, &mut self.commands);
        }
    }

    /// Equip slot `slot` dropped at `point` over a carried bag's slot
    /// (the Inventory Bags window's, or the docked bag's): the unequip order
    /// into it; `None` elsewhere.
    pub(super) fn unequip_to(
        &self,
        tree: &mut Tree,
        slot: usize,
        point: [f32; 2],
        hero: Option<u32>,
    ) -> Option<ItemOrder> {
        use eden_client::game_order::GameOrder;
        let player = self.store.player()?;
        let bag_slot = self
            .window
            .as_ref()
            .and_then(|w| w.slot_under(tree, point))
            .and_then(|(page, to)| Some((*self.pages.get(page)?, to)))
            .or_else(|| {
                let (bag, to) = self.equip.as_ref()?.docked_under(tree, point)?;
                Some((BagSlot(u8::try_from(bag).ok()?), to))
            });
        let (bag, to) = bag_slot?;
        let bag_id = player.bag_at(bag)?.id.0;
        let (equip_slot, to) = (u8::try_from(slot).ok()?, u8::try_from(to).ok()?);
        Some(ItemOrder::Game(match hero {
            Some(agent) => GameOrder::UnequipHero {
                agent,
                equip_slot,
                bag_id,
                slot: to,
            },
            None => GameOrder::Unequip {
                equip_slot,
                bag_id,
                slot: to,
            },
        }))
    }
}
