//! What the bags and the figure hold, for the other windows.

use eden_client::inventory::naming;
use eden_client::inventory::tools;
use eden_client::ui_strings::WireText;
use eden_ui::game::inventory::SlotItem;

use super::InventoryHost;

impl InventoryHost {
    /// The item's coded name `(item, flags, 0)` (`eden_client::inventory::
    /// naming`); `None` for an item the store does not know at high detail.
    pub fn item_name(&self, item: u32, flags: u32) -> Option<WireText> {
        naming::coded_name(self.store.item(item)?, flags, 0)
    }

    /// `item`'s mod code stream; `None` below high detail.
    pub fn item_codes(&self, item: u32) -> Option<&[u32]> {
        Some(&self.store.item(item)?.high.as_ref()?.codes)
    }

    /// `item`'s loot reservation owner (`StoC 309`) while it runs.
    pub fn reservation_owner(&self, item: u32) -> Option<u16> {
        self.ground.reservation_owner(item)
    }

    /// See [`Self::take_clicks`].
    pub fn player_inventory(&self) -> Option<&eden_client::inventory::Inventory> {
        self.store.player()
    }

    pub(super) fn item_at(&self, bag: usize, slot: usize) -> Option<u32> {
        let b = *self.pages.get(bag)?;
        self.store.bag_items(b)?.get(slot).copied().flatten()
    }

    /// The character's gold (the guild invite box's
    /// check, `world_ui::hud::guild`).
    pub fn character_gold(&self) -> u32 {
        self.store.gold().0
    }

    /// The character's and the storage's gold (the Gold widget,
    /// `world_ui::hud::timers`).
    pub fn gold(&self) -> (u32, u32) {
        self.store.gold()
    }

    /// Item `id` as the store knows it (the merchant window's value, flags
    /// and type).
    pub fn item(&self, id: u32) -> Option<&eden_client::inventory::Item> {
        self.store.item(id)
    }

    /// Every item the store holds.
    pub fn items(&self) -> impl Iterator<Item = &eden_client::inventory::Item> {
        self.store.items()
    }

    /// The carried bags' items (bag slot 0–4), bag then slot order (the
    /// merchant shot's invented stock).
    pub fn carried_items(&self) -> Vec<u32> {
        (0..eden_client::inventory::BASIC_BAG_SLOTS)
            .filter_map(|s| self.store.bag_items(eden_client::inventory::BagSlot(s)))
            .flat_map(|items| items.iter().flatten().copied())
            .collect()
    }

    /// One carried bag's items (bag slot `bag`, 0–4), in slot order,
    /// and the item that is the bag: the merchant's
    /// Sell groups.
    pub fn bag_contents(&self, bag: u8) -> (Vec<u32>, Option<u32>) {
        let slot = eden_client::inventory::BagSlot(bag);
        let items = self
            .store
            .bag_items(slot)
            .map_or_else(Vec::new, |items| items.iter().flatten().copied().collect());
        (items, self.store.bag_item(slot))
    }

    /// The player's equipped weapon hands (equipped bag slots 0 and
    /// 1).
    pub fn weapon_hands(&self) -> [Option<u32>; 2] {
        let equipped = self.store.equipped().unwrap_or_default();
        [
            equipped.first().copied().flatten(),
            equipped.get(1).copied().flatten(),
        ]
    }

    /// The item at carried bag `bag` (bag slot, 0-based)
    /// slot `slot` (0-based), if any.
    pub fn bag_slot_item(&self, bag: u8, slot: usize) -> Option<u32> {
        let items = self.store.bag_items(eden_client::inventory::BagSlot(bag))?;
        items.get(slot).copied().flatten()
    }

    /// `GetItemBySlot(Equipped_Items, slot)` (1-based).
    pub fn equipped_at(&self, slot: u8) -> Option<u32> {
        let at = usize::from(slot.checked_sub(1)?);
        self.store.equipped()?.get(at).copied().flatten()
    }

    /// `FindItemsBy(Backpack, Bag_2, …)` for `/dropitem`: the
    /// carried items (bags 0–3, in bag and slot order) whose model id is
    /// `model` and that are not customised, with their quantities.
    pub fn carried_by_model(&self, model: u32) -> Vec<(u32, u16)> {
        (0..4u8)
            .filter_map(|s| self.store.bag_items(eden_client::inventory::BagSlot(s)))
            .flat_map(|items| items.iter().flatten().copied())
            .filter_map(|id| {
                let item = self.store.item(id)?;
                (item.high.as_ref()?.model_id == model && !item.customized)
                    .then_some((id, item.quantity))
            })
            .collect()
    }

    /// The equipped items, by equip slot.
    pub fn equipped_items(&self) -> Vec<u32> {
        self.store
            .equipped()
            .map_or_else(Vec::new, |items| items.iter().flatten().copied().collect())
    }

    /// Item `id`'s item type, if the store knows it (the HUD's Bundle
    /// button).
    pub fn item_type(&self, id: u32) -> Option<u8> {
        self.store.item(id).map(|item| item.data.item_type)
    }

    /// The equipped weapon's `ItemData` flags (slot 0), if one is equipped and
    /// known.
    pub fn weapon_flags(&self) -> Option<u32> {
        let weapon = self.store.equipped()?.first().copied().flatten()?;
        self.store.item(weapon).map(|item| item.data.flags)
    }

    /// One item as a slot draws it (the weapon bar's too).
    pub fn slot_item(&self, id: u32) -> Option<SlotItem> {
        let item = self.store.item(id)?;
        Some(SlotItem {
            file_id: item.data.file_id,
            quantity: item.quantity,
            flags: item.data.flags,
            color: item.data.color,
            material: item.data.material,
            // `show_in_outpost` /
            // `show_in_explorable` (`InventoryOverlayWidget::Draw` 105-116).
            highlight: tools::overlay_colour(item)
                .filter(|_| self.features.highlight && self.overlay_here()),
            rarity_border: self.features.rarity_border,
        })
    }
}
