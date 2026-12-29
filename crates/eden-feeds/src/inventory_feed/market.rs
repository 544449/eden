//! Selling on the market from an item's menu.

use eden_client::inventory::naming::ItemTables;
use eden_client::ui_strings::{StringKey, StringService};
use eden_client::web_feeds::market::sell::{self, SellTexts};
use eden_client::web_feeds::market::shop::ShopEdit;
use eden_ui::game::Tree;

use super::menu::{IDENTIFY_MENU, eden};
use super::{InventoryHost, MarketSell, MenuRow};

impl MarketSell {
    /// `AddItemToSell` (`pending_add_to_sell.reset(item)`).
    pub(super) fn add(&mut self, item: u32) {
        self.item = Some(item);
    }

    /// `pending_add_to_sell.reset(0)`: the texts let go.
    pub(super) fn reset(&mut self, service: &mut StringService) {
        self.item = None;
        if let Some(t) = self.texts.take() {
            t.release(service);
        }
    }
}

impl InventoryHost {
    /// The sell shot page: the demo inventory's first backpack item's menu
    /// with My Shop set up (the bags window opened for it); `identify`: led
    /// by the identification kit's Identify All rows.
    pub fn open_sell_menu_shot(&mut self, tree: &mut Tree, identify: bool) {
        if self.window.is_none() {
            self.toggle(tree);
            self.market_sell.shot_bags = true;
        }
        self.market_sell.shop = true;
        let Some(item) = (0..usize::from(u8::MAX)).find_map(|slot| self.item_at(0, slot)) else {
            return;
        };
        let Some(at) = self.window.as_ref().and_then(|w| tree.abs_rect(w.window)) else {
            return;
        };
        let mut rows: Vec<(StringKey, MenuRow)> = if identify {
            IDENTIFY_MENU
                .iter()
                .map(|&(t, f)| (eden(t, None), MenuRow::Identify(f)))
                .collect()
        } else {
            Vec::new()
        };
        self.item_menu_rows(item, &mut rows);
        let slot = eden_ui::game::Rect::new(at.x + 20.0, at.y + 60.0, 40.0, 40.0);
        self.show_menu(tree, item, 0, slot, rows);
    }

    /// The sell shot page closed: the bags window it opened, its menu.
    pub fn close_sell_menu_shot(&mut self, tree: &mut Tree) {
        if std::mem::take(&mut self.market_sell.shot_bags) {
            self.menu = None;
            if let Some(w) = self.window.take() {
                w.close(tree);
            }
        }
    }

    /// My Shop is set up (`my_shop.valid()`), set each frame by the market.
    pub const fn set_market_shop(&mut self, valid: bool) {
        self.market_sell.shop = valid;
    }

    /// `CanSellItem`: My Shop set up and the item tradable, not customised.
    pub(super) fn can_sell_on_market(&self, item: u32) -> bool {
        self.market_sell.shop && self.store.item(item).is_some_and(sell::sellable)
    }

    /// An item waits for its listing (the market frame then knows whether
    /// the map is pre-Searing).
    pub const fn market_sell_pending(&self) -> bool {
        self.market_sell.item.is_some()
    }

    /// `CheckPendingAddToSell`: the picked item's English texts asked of
    /// the string service until they land, then its new listing for the
    /// edit window ([`Self::take_market_listing`]); dropped when it can no
    /// longer be sold. `attribute_name`: an attribute's name string id.
    pub fn market_sell_frame(
        &mut self,
        service: &mut StringService,
        tables: &dyn ItemTables,
        attribute_name: &dyn Fn(u8) -> Option<u32>,
        pre: bool,
    ) {
        let Some(id) = self.market_sell.item else {
            return;
        };
        if !self.can_sell_on_market(id) {
            self.market_sell.reset(service);
            return;
        }
        let Some(item) = self.store.item(id) else {
            return;
        };
        if self.market_sell.texts.is_none() {
            let attribute = sell::requirement(item).and_then(|(a, _)| attribute_name(a));
            self.market_sell.texts = SellTexts::ask(service, id, item, tables, attribute);
            if self.market_sell.texts.is_none() {
                tracing::info!(id, "market sell: the item has no name yet");
                self.market_sell.item = None;
                return;
            }
        }
        let Some(texts) = self.market_sell.texts.as_mut() else {
            return;
        };
        texts.poll(service);
        if let Some(edit) = texts.listing(item, pre) {
            self.market_sell.listing = Some(edit);
            self.market_sell.reset(service);
        }
    }

    /// A listing as if its texts had landed (the world's tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn queue_market_listing(&mut self, edit: ShopEdit) {
        self.market_sell.listing = Some(edit);
    }

    /// What [`Self::set_market_shop`] last set (the world's tests).
    #[cfg(any(test, feature = "test-support"))]
    pub const fn market_shop(&self) -> bool {
        self.market_sell.shop
    }

    /// The listing to open in the item window, once.
    pub const fn take_market_listing(&mut self) -> Option<ShopEdit> {
        self.market_sell.listing.take()
    }

    /// The market searches asked for since the last call
    /// (`GWMarketWindow::SearchItem`).
    pub fn take_market_searches(&mut self) -> Vec<String> {
        std::mem::take(&mut self.market_searches)
    }
}
