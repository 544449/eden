//! The remembered dialogs' reopen when a map's game view is made: each
//! floating dialog whose open state the client keeps
//! (`eden_ui::game::layout::REMEMBERED_DIALOGS`) and that a Start menu item
//! opens reopens when its row's visible bit is set and the item can execute
//! on this map ([`due`]); one already open stays as it is.
//!
//! | Dialog | Here |
//! |---|---|
//! | the twelve in [`REOPEN`] but the map window | [`WorldUi::reopen_remembered`], once per world, through the item's own open |
//! | `MapWindow` | the map host's restore, once the map is drawn (`maps_hud`), by [`due`] |
//! | `AgentCommander0..6` | the hero panels at the party's first rows, each slot's bit (`hud::heroes`) |
//! | `PartyMinions` | not reopened: its row names no Start menu item (`hud::minions`, opened by `0xfd`) |
//! | `InvAuxiliary` | not reopened: its row keeps no open state; the game view's create shows it while the unclaimed bag holds an item (`inventory_feed::unclaimed`) |
//!
//! A dialog's row bit is set by its open and cleared by its close
//! (`eden_ui::game::Tree::remove`), so a map change reopens what was open.

use eden_client::agent_text::filter::MissionMap;
use eden_client::start_menu::{self, Context, Item};
use eden_ui::game::layout::WindowKey;
use eden_ui::game::{LayoutFile, Resources, Tree};

use super::WorldUi;

/// The map window's key.
pub const MAP_WINDOW: WindowKey = WindowKey(0x46);

/// Each reopened dialog's window key and the Start menu item that opens it,
/// in the floating-dialog table's order: the client reopens them in that
/// order, each new dialog on top, so the last one reopened ends on top and
/// active. No stacking order is saved.
pub const REOPEN: [(WindowKey, u8); 12] = [
    (WindowKey(0x3a), 1),  // Attributes
    (WindowKey(0x3c), 2),  // DeckBuilder
    (WindowKey(0x3e), 4),  // Friends
    (WindowKey(0x3f), 5),  // Guild
    (WindowKey(0x41), 6),  // HelpGuide
    (WindowKey(0x42), 7),  // Inventory
    (WindowKey(0x44), 0),  // InvAggregate
    (MAP_WINDOW, 9),       // MapWindow
    (WindowKey(0x48), 10), // ObserveSelect
    (WindowKey(0x4d), 14), // PartySearch
    (WindowKey(0x53), 15), // Quest
    (WindowKey(0x55), 16), // ScoreChart
];

/// Whether `key`'s dialog reopens: one of [`REOPEN`], its row's visible bit
/// set in `rows`, and its Start menu item executable in `ctx`.
pub fn due(rows: &LayoutFile, key: WindowKey, ctx: &Context) -> bool {
    let Some(item) = REOPEN
        .iter()
        .find(|r| r.0 == key)
        .and_then(|r| Item::new(r.1))
    else {
        return false;
    };
    rows.rows.get(&key).is_some_and(|r| r.visible) && start_menu::can_execute(item, ctx)
}

/// The dialogs [`WorldUi::reopen_remembered`] opens: the [`due`] ones but the
/// map window, none already open.
pub fn to_open(tree: &Tree, ctx: &Context) -> Vec<Item> {
    REOPEN
        .iter()
        .filter(|&&(key, _)| key != MAP_WINDOW && due(tree.placements(), key, ctx))
        .filter(|&&(key, _)| tree.windows_keyed(key.0..=key.0).is_empty())
        .filter_map(|&(_, item)| Item::new(item))
        .collect()
}

impl WorldUi {
    /// Once per world, when the tree holds the account's rows and the map
    /// and its mission row are known: the [`to_open`] dialogs open.
    pub(super) fn reopen_remembered(&mut self, tree: &mut Tree, res: &mut Resources) {
        let map_known = self
            .name_context
            .map
            .is_some_and(|m| m != MissionMap::Loading);
        if self.reopened
            || !map_known
            || self.party_host.mission_row().is_none()
            || !self.account_layout_settled()
        {
            return;
        }
        self.reopened = true;
        // The mobile menu's pages are not remembered.
        if tree.is_mobile() {
            return;
        }
        for item in to_open(tree, self.start_menu.context()) {
            tracing::info!(item = item.index(), "remembered dialog reopened");
            self.run_start_menu_item(tree, res, item);
        }
    }

    /// Whether the map window reopens with the map ([`due`]).
    pub fn map_window_due(&self, tree: &Tree) -> bool {
        !tree.is_mobile()
            && self.account_layout_settled()
            && due(tree.placements(), MAP_WINDOW, self.start_menu.context())
    }
}

#[cfg(test)]
mod tests;
