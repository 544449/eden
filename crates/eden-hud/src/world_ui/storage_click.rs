//! The world's half of GWToolbox's `ItemClickCallback`
//! extras (`eden_client::qol::storage_move::on_click`): each bag click is a
//! kit's Ctrl+click, Ctrl's move (Shift: the client's move prompt first),
//! or Alt's trade offer; a double click with a trade open offers. Only the
//! player's own clicks send, with the client's own orders (`CtoS 114` /
//! `117`, the kit jobs' `108`, the trade offer).

use std::collections::BTreeSet;

use eden_client::agent_text::filter::MissionMap;
use eden_client::inventory::tools::{self, Kind};
use eden_client::qol::QolPrefs;
use eden_client::qol::storage_move::{
    self, ClickAction, ClickMods, KitKind, MATERIAL_STORAGE_FEATURE, Sizing,
};
use eden_ui::game::Tree;

/// The game's key code `0x02`, either Shift (`eden_platform::keys`).
const SHIFT: u8 = 0x02;
/// The game's key codes `0x00` (left Alt) and `0x72` (right Alt).
const ALTS: [u8; 2] = [0x00, 0x72];

/// The Shift and Alt keys down (GWToolbox's `ImGui::IsKeyDown(ImGuiMod_*)`).
#[derive(Debug, Default)]
pub(super) struct HeldMods {
    shift: BTreeSet<u8>,
    alt: BTreeSet<u8>,
}

impl HeldMods {
    /// One key transition.
    pub(super) fn key(&mut self, ui_key: u8, pressed: bool) {
        let set = if ui_key == SHIFT {
            &mut self.shift
        } else if ALTS.contains(&ui_key) {
            &mut self.alt
        } else {
            return;
        };
        if pressed {
            set.insert(ui_key);
        } else {
            set.remove(&ui_key);
        }
    }

    /// Either Shift is down.
    pub(super) fn shift_held(&self) -> bool {
        !self.shift.is_empty()
    }

    /// Either Alt is down.
    pub(super) fn alt_held(&self) -> bool {
        !self.alt.is_empty()
    }
}

impl super::WorldUi {
    /// The account's material storage size, `GetMaterialStorageStackSize`
    /// over the feature rows (`StoC 15`), and `quantity` of a stack.
    pub(super) fn storage_sizing(&self, quantity: u16) -> Sizing {
        let total = self.account_feature_total(MATERIAL_STORAGE_FEATURE);
        Sizing {
            quantity,
            material_max: storage_move::material_stack_size(total),
        }
    }

    /// After the inventory's notifies: the clicks, the move prompt's
    /// quantities and the double clicks.
    pub(super) fn storage_clicks(&mut self, tree: &mut Tree) {
        let prefs = QolPrefs::from_prefs(self.options.prefs()).storage;
        let outpost = self.name_context.map == Some(MissionMap::Outpost);
        let trade_open = self.inventory_host.trade_open();
        // The slot menu's instance switches, whole stacks' Shift.
        let instance = match self.name_context.map {
            Some(MissionMap::Outpost) => Some(true),
            Some(MissionMap::Explorable) => Some(false),
            Some(MissionMap::Loading) | None => None,
        };
        self.inventory_host
            .set_click_context(instance, self.held_mods.shift_held());
        self.inventory_host
            .set_trade_double_click(storage_move::offers_on_double_click(
                prefs, outpost, trade_open,
            ));
        let mods = ClickMods {
            ctrl: self.alert_held(),
            shift: !self.held_mods.shift.is_empty(),
            alt: !self.held_mods.alt.is_empty(),
        };
        let mut moves = Vec::new();
        for item in self.inventory_host.take_clicks() {
            let Some((kit, quantity)) = self.inventory_host.item(item).map(|i| {
                let kit = match tools::kind(i) {
                    Kind::IdentificationKit => KitKind::Identify,
                    Kind::SalvageKit | Kind::ExpertSalvageKit | Kind::PerfectSalvageKit => {
                        KitKind::Salvage
                    }
                    Kind::Other => KitKind::Other,
                };
                (kit, i.quantity)
            }) else {
                continue;
            };
            match storage_move::on_click(prefs, kit, mods, outpost, quantity, trade_open) {
                ClickAction::None => {}
                ClickAction::IdentifyAll => self.inventory_host.identify_all_with(item),
                ClickAction::SalvageAll => self.inventory_host.ask_salvage_all(tree, item),
                ClickAction::SplitPrompt => self.inventory_host.prompt_split(tree, item),
                ClickAction::Move => moves.push(item),
                ClickAction::Offer => self.storage_offer(tree, item),
            }
        }
        if !moves.is_empty() {
            self.qol_move_items(&moves);
        }
        for (item, quantity) in self.inventory_host.take_split_moves() {
            self.storage_split_move(item, quantity, prefs);
        }
        for item in self.inventory_host.take_double_clicks() {
            self.storage_offer(tree, item);
        }
    }

    /// `MoveItem(item, quantity)` after the move prompt's OK.
    fn storage_split_move(&mut self, item: u32, quantity: u16, prefs: storage_move::StoragePrefs) {
        let size = self.storage_sizing(quantity);
        let host = &self.inventory_host;
        let Some(inv) = host.player_inventory() else {
            return;
        };
        let lookup = |i: u32| host.item(i);
        let pane = host.open_storage_pane();
        let orders = storage_move::plan_sized(item, inv, &lookup, pane, prefs, size);
        if !orders.is_empty() {
            tracing::info!(
                orders = orders.len(),
                "ctrl+shift+click storage move (CtoS 114/117) sent"
            );
        }
        self.inventory_host.push_orders(orders);
    }

    /// The trade offer of a click: the orders that bring it to the bags;
    /// nothing unless `CanOfferToTrade` (`IsTradable`, not
    /// yet offered, fewer than seven).
    fn storage_offer(&mut self, tree: &mut Tree, item: u32) {
        if !self.inventory_host.can_offer(item) {
            tracing::debug!("trade offer: the item cannot be offered (CanOfferToTrade)");
            return;
        }
        let orders = self.inventory_host.offer_to_trade(tree, item);
        if !orders.is_empty() {
            tracing::info!("trade offer: the item moves to the bags first (CtoS 114)");
        }
        self.inventory_host.push_orders(orders);
    }
}

impl super::WorldUi {
    /// After the inventory's notifies: the items clicked
    /// with the Alert (Ctrl) hold, in an outpost, with the switch on, move
    /// to or from storage (`eden_client::qol::storage_move`); the orders are
    /// the client's own `CtoS 114` / `117`.
    pub(in crate::world_ui) fn qol_item_clicks(&mut self, tree: &mut Tree) {
        // The click extras decide (`storage_click`).
        self.storage_clicks(tree);
    }

    /// [`Self::qol_item_clicks`]' moves for `clicks`.
    pub(in crate::world_ui) fn qol_move_items(&mut self, clicks: &[u32]) {
        let prefs = QolPrefs::from_prefs(self.options.prefs()).storage;
        let outpost = self.name_context.map == Some(MissionMap::Outpost);
        if !prefs.moves_on_click(self.alert_held(), outpost) {
            return;
        }
        let host = &self.inventory_host;
        let Some(inv) = host.player_inventory() else {
            return;
        };
        let lookup = |i: u32| host.item(i);
        let pane = host.open_storage_pane();
        // The account's material storage size.
        let size = self.storage_sizing(u16::MAX);
        let orders: Vec<_> = clicks
            .iter()
            .flat_map(|&item| storage_move::plan_sized(item, inv, &lookup, pane, prefs, size))
            .collect();
        if !orders.is_empty() {
            tracing::info!(
                orders = orders.len(),
                "ctrl+click storage move (CtoS 114/117) sent"
            );
        }
        self.inventory_host.push_orders(orders);
    }
}

#[cfg(test)]
mod tests;
