//! The Bundle HUD control: each agent's equip
//! slot 0 from `109`/`110`/`111` (the party feed's `HeldItem`), and the
//! "Drop Item" button shown while the controlled character holds a bundle
//! (slot 0 an item of item type 6, the agent's bundle item).
//!
//! The click's order, `CtoS 46 OrderDropBundleItem`, is sent on the item path,
//! with a log line. The active weapon set's key drops it too
//! (`weapons::WeaponHost`). Action `0xcd` and the commander button are not
//! wired. The item's type is the inventory store's (the item data's `type`); an
//! item the store does not know reads as no bundle.
//!
//! Eden-original glue; the rule is the client's.

use std::collections::BTreeMap;

use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
// item type 6: a bundle.
use eden_client::inventory::tools::item_type::BUNDLE as BUNDLE_ITEM_TYPE;
use eden_ui::game::bundle::BundleButton;
use eden_ui::game::{Notify, Tree};

/// The agents' slot 0 and the button.
#[derive(Debug, Default)]
pub(crate) struct BundleHost {
    held: BTreeMap<u32, u32>,
    button: Option<BundleButton>,
    shown: bool,
    /// The clicks' `46`s, for the host to send.
    orders: Vec<ItemOrder>,
    /// The observer flag: no `Bundle`.
    observing: bool,
}

impl BundleHost {
    /// `agent`'s slot 0 now holds `item` (0: empty).
    pub(crate) fn held(&mut self, agent: u32, item: u32) {
        if item == 0 {
            self.held.remove(&agent);
        } else {
            self.held.insert(agent, item);
        }
    }

    /// `agent` carries a bundle; `item_type` as [`Self::frame`]'s.
    pub(crate) fn holds(&self, agent: u32, item_type: impl Fn(u32) -> Option<u8>) -> bool {
        self.held.get(&agent).copied().and_then(item_type) == Some(BUNDLE_ITEM_TYPE)
    }

    /// A map load: the agents are the instance's.
    pub(crate) fn reset(&mut self) {
        self.held.clear();
    }

    /// The observer flag, before [`Self::frame`].
    pub(crate) const fn set_observing(&mut self, on: bool) {
        self.observing = on;
    }

    /// One frame: the button follows the controlled character's slot 0;
    /// `item_type` is the store's item type of an item.
    pub(crate) fn frame(
        &mut self,
        tree: &mut Tree,
        controlled: Option<u32>,
        item_type: impl Fn(u32) -> Option<u8>,
    ) {
        let holds = controlled.is_some_and(|agent| self.holds(agent, item_type));
        if self.observing {
            if let Some(b) = self.button.take() {
                b.close(tree);
                self.shown = false;
            }
            return;
        }
        let button = self.button.get_or_insert_with(|| BundleButton::open(tree));
        if holds != self.shown {
            button.set_held(tree, holds);
            self.shown = holds;
        }
    }

    /// The button's click: `CtoS 46`, queued. `true` when taken.
    pub(crate) fn on_notify(&mut self, n: Notify) -> bool {
        if !self.button.as_ref().is_some_and(|b| b.clicked(n)) {
            return false;
        }
        tracing::info!("bundle drop (CtoS 46) sent");
        self.orders.push(ItemOrder::Game(GameOrder::DropBundleItem));
        true
    }

    /// The pad's back (`0x12e`) drops a held bundle
    /// (the bundle drop order): `CtoS 46`, queued, when the
    /// button is shown. `true` when taken.
    pub(crate) fn drop_held(&mut self) -> bool {
        if !self.shown {
            return false;
        }
        tracing::info!("bundle drop (CtoS 46) sent by the gamepad");
        self.orders.push(ItemOrder::Game(GameOrder::DropBundleItem));
        true
    }

    /// The button is shown: the controlled character holds a bundle.
    pub(crate) fn shown(&self) -> bool {
        self.shown
    }

    /// The orders since the last call.
    pub(crate) fn take_orders(&mut self) -> Vec<ItemOrder> {
        std::mem::take(&mut self.orders)
    }
}
