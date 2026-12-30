//! The storage window.

use eden_client::inventory::{BagSlot, InventoryUpdate, ItemOrder, MATERIALS_SLOT, STORAGE_FIRST};
use eden_ui::game::Tree;
use eden_ui::game::inventory::storage::{MATERIALS_TAB, StorageView, StorageWindow};

use super::{InventoryHost, mobile};

/// The interact kind for the Xunlai storage.
pub(super) const INTERACT_STORAGE: u8 = 0;

impl InventoryHost {
    /// The whole stack moved to `slot` of `bag` (the mobile page's
    /// actions).
    pub(super) fn push_store_move(&mut self, item: u32, bag: u8, slot: usize) {
        if let Some((bag, slot)) = self.bag_place(item, BagSlot(bag), Some(slot)) {
            self.commands.push(ItemOrder::Move { item, bag, slot });
        }
    }

    /// The item in storage pane `pane` (its bag slot), slot `slot`.
    pub(super) fn storage_item(&self, pane: u8, slot: usize) -> Option<u32> {
        self.store
            .bag_items(BagSlot(pane))?
            .get(slot)
            .copied()
            .flatten()
    }

    /// Deposit All Materials' orders now.
    pub(super) fn material_deposits(&self) -> Vec<ItemOrder> {
        self.store.player().map_or_else(Vec::new, |inv| {
            eden_client::qol::storage_move::deposit_materials(inv, &|id| self.store.item(id))
        })
    }

    /// The storage window's view: the unlocked panes, material storage, gold.
    pub(super) fn storage_view(&self) -> StorageView {
        let panes = self
            .store
            .storage_panes()
            .into_iter()
            .filter_map(|slot| Some((slot.0, self.bag_view(slot)?)))
            .collect();
        let (can_deposit, can_withdraw) = self.store.can_transfer_gold();
        // The material storage page by the open's flag bit 1, the anniversary
        // pane's gift by bit 2.
        let (materials, anniversary) = self.store.storage_flags();
        StorageView {
            panes,
            materials: materials
                .then(|| self.bag_view(BagSlot(MATERIALS_SLOT)).unwrap_or_default()),
            anniversary,
            gold: self.store.gold().1,
            can_deposit,
            can_withdraw,
            can_deposit_materials: !self.material_deposits().is_empty(),
        }
    }

    /// The storage window's buttons sized by their measured labels
    /// (`StorageWindow::measure`).
    pub fn measure_storage(&mut self, tree: &mut Tree, res: &mut eden_ui::game::Resources) {
        if let Some(s) = self.storage.as_mut() {
            s.measure(tree, res);
        }
        // The slot menu at its widest label (a translation outgrows it).
        if let Some(w) = self.window.as_ref() {
            w.measure_menu(tree, res);
        }
        // The PvP window's row texts and swatches.
        self.pvp.measure(tree, res);
        self.mobile_panel(tree, res);
        if self.trade.as_ref().is_some_and(|t| t.measure(tree, res)) {
            self.refresh_trade(tree);
        }
        // The gold prompt's Max button at its label's width.
        if let Some((split, _)) = self.split.as_ref() {
            split.measure(tree, res);
        }
    }

    /// Re-projects an open storage window.
    pub(super) fn refresh_storage(&mut self, tree: &mut Tree) {
        let view = if self.mobile.side == Some(mobile::Side::Unclaimed) {
            self.unclaimed_view()
        } else {
            self.storage_view()
        };
        if let Some(s) = self.storage.as_mut() {
            s.update(tree, &view);
        }
    }

    /// The storage window just opened goes to the kept page; it stays on its
    /// first one when the kept page is locked or not there.
    pub(super) fn show_kept_pane(&mut self, tree: &mut Tree) {
        let kept = usize::try_from(self.storage_page).ok();
        let pane = if kept == Some(MATERIALS_TAB) {
            Some(MATERIALS_SLOT)
        } else {
            let kept = u8::try_from(self.storage_page).ok();
            kept.and_then(|p| p.checked_add(STORAGE_FIRST))
        };
        if let (Some(pane), Some(s)) = (pane, self.storage.as_mut()) {
            s.open_pane(tree, pane);
            self.refresh_storage(tree);
        }
    }

    /// The player chose the page now shown: it opens next time.
    pub(super) fn keep_storage_pane(&mut self) {
        let page = match self.open_storage_pane() {
            Some(MATERIALS_SLOT) => u32::try_from(MATERIALS_TAB).ok(),
            Some(pane) => pane.checked_sub(STORAGE_FIRST).map(u32::from),
            None => None,
        };
        if let Some(page) = page {
            self.storage_page = page;
            self.storage_page_write = Some(page);
        }
    }

    /// Each frame, `pref` (the kept page in the Options model): the host's
    /// owed write first, else the model's value is adopted.
    pub const fn sync_storage_pane(&mut self, pref: u32) -> Option<u32> {
        let write = self.storage_page_write.take();
        if write.is_none() {
            self.storage_page = pref;
        }
        write
    }

    /// See [`Self::take_clicks`].
    pub fn open_storage_pane(&self) -> Option<u8> {
        let storage = self.storage.as_ref().filter(|_| self.storage_shown());
        storage.and_then(StorageWindow::active_pane)
    }

    /// Whether the chest blocked (each frame).
    pub const fn set_storage_blocked(&mut self, on: bool) {
        self.storage_block.0 = on;
    }

    /// Whether an open was refused since the last call.
    pub const fn take_storage_denied(&mut self) -> bool {
        std::mem::replace(&mut self.storage_block.1, false)
    }

    /// An open may show the chest; a refused one is noted.
    pub(super) const fn storage_allowed(&mut self) -> bool {
        if self.storage_block.0 {
            self.storage_block.1 = true;
        }
        !self.storage_block.0
    }

    /// The Xunlai storage window is open.
    pub fn storage_shown(&self) -> bool {
        self.storage.is_some() && self.mobile.side != Some(mobile::Side::Unclaimed)
    }

    /// GWToolbox's `CmdChest`: the storage window closed when it
    /// is open (`DestroyUIComponent(InvAccount)`), else opened as GWCA's
    /// `OpenXunlaiWindow(true, true)` does, with both pane bits, as
    /// `131 InteractUi` kind 0 opens it; client-local, no `CtoS`. Returns
    /// whether it opened.
    pub fn toggle_storage(&mut self, tree: &mut Tree) -> bool {
        use eden_client::inventory::storage_flag;
        if self.storage_shown() && self.mobile.side.is_some() {
            self.close_equipment(tree);
            return false;
        }
        if tree.is_mobile() {
            if !self.storage_allowed() {
                return false;
            }
            // The next frame opens the page ([`Self::mobile_side`]).
            self.mobile.opens_storage = true;
            return true;
        }
        if let Some(s) = self.storage.take() {
            // Its gold prompt goes with it: an OK there would still move gold.
            if let Some((split, _)) = self.split.take() {
                split.close(tree);
            }
            s.close(tree);
            return false;
        }
        if !self.storage_allowed() {
            return false;
        }
        self.store.apply(InventoryUpdate::StorageOpen {
            flags: storage_flag::MATERIALS | storage_flag::ANNIVERSARY,
        });
        self.store.take_storage_open();
        self.storage = Some(StorageWindow::open(tree, &self.storage_view()));
        self.show_kept_pane(tree);
        true
    }
}
