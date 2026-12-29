//! An item's menu.

use eden_client::eden_text::EdenText;
use eden_client::inventory::naming::ItemTables;
use eden_client::inventory::tools::{IdentifyFilter, SalvageFilter};
use eden_client::ui_strings::{StringKey, StringService};
use eden_ui::game::Tree;
use eden_ui::game::strings::TextSlot;
use eden_ui::game::text::LabelText;

use super::{InventoryHost, MenuRow, SlotMenu};

/// GWToolbox's Identify All menu (`InventoryManager::DrawItemContextMenu`):
/// its labels and jobs, in order. "Identify All Blue Items" is not offered
/// (`eden_client::inventory::tools`).
pub(super) const IDENTIFY_MENU: [(EdenText, IdentifyFilter); 3] = [
    (EdenText::IdentifyAll, IdentifyFilter::All),
    (EdenText::IdentifyAllPurple, IdentifyFilter::Purple),
    (EdenText::IdentifyAllGold, IdentifyFilter::Gold),
];

/// GWToolbox's Salvage All menu on a salvage kit, less "White" (the module
/// docs of `eden_client::inventory::tools`).
pub(super) const SALVAGE_MENU: [(EdenText, SalvageFilter); 3] = [
    (EdenText::SalvageAllBlue, SalvageFilter::BlueAndLower),
    (EdenText::SalvageAllPurple, SalvageFilter::PurpleAndLower),
    (EdenText::SalvageAllGold, SalvageFilter::GoldAndLower),
];

/// One of Eden's strings as a label key.
pub(super) const fn eden(text: EdenText, num: Option<u32>) -> StringKey {
    StringKey::Eden { text, num }
}

impl InventoryHost {
    /// The picked item's English wiki name
    /// (`eden_client::item_name`, GWToolbox's `wiki_name` in English), asked
    /// of the string service until it lands, then `SearchWiki`'s URL
    /// (`quest_path::qol::search_url`; an empty name opens nothing), or
    /// for "Search on GWMarket" the name itself (`SearchItem`: an empty one
    /// searches nothing).
    pub fn wiki_frame(&mut self, service: &mut StringService, tables: &dyn ItemTables) {
        let (pending, names, urls) = &mut self.wiki;
        let Some((id, market)) = *pending else {
            return;
        };
        let Some(item) = self.store.item(id) else {
            *pending = None;
            names.release(service);
            return;
        };
        names.request(service, id, item, tables);
        names.poll(service);
        let Some(name) = names.get(id) else {
            return;
        };
        *pending = None;
        names.release(service);
        if market {
            if !name.name_en.is_empty() {
                self.market_searches.push(name.name_en.clone());
            }
        } else if let Some(url) = eden_client::quest_path::qol::search_url(&name.name_en) {
            urls.push(url);
        } else {
            tracing::info!(id, "item wiki: no English name, nothing opened");
        }
    }

    /// The item menu's rows for any item, after a kit's own.
    pub(super) fn item_menu_rows(&self, item: u32, rows: &mut Vec<(StringKey, MenuRow)>) {
        let features = self.features;
        if features.sort {
            rows.push((eden(EdenText::SortInventory, None), MenuRow::Sort));
        }
        // `DrawItemContextMenu` 2531–2544.
        if let Some(row) = self.merchant_row(item) {
            rows.push(row);
        }
        // `DrawItemContextMenu` 2448.
        if features.wiki_link {
            rows.push((eden(EdenText::ItemMenuWiki, None), MenuRow::Wiki));
        }
        // `DrawItemContextMenu` 2452: the switch and `IsTradable`.
        let tradable = self
            .store
            .item(item)
            .is_some_and(|i| i.data.flags & eden_client::qol::storage_move::NOT_TRADABLE == 0);
        if features.market_search && tradable {
            let text = eden(EdenText::ItemMenuSearchOnMarket, None);
            rows.push((text, MenuRow::MarketSearch));
        }
        // `DrawItemContextMenu` 2463–2468: `CanSellItem`.
        if self.can_sell_on_market(item) {
            let text = eden(EdenText::ItemMenuSellOnMarket, None);
            rows.push((text, MenuRow::SellOnMarket));
        }
    }

    /// The wiki searches to open now (`MapsHud::open_wikis`).
    pub fn take_wiki_urls(&mut self) -> Vec<String> {
        std::mem::take(&mut self.wiki.2)
    }

    /// Opens the slot menu for `item` with `rows`.
    pub(super) fn show_menu(
        &mut self,
        tree: &mut Tree,
        item: u32,
        bag: usize,
        at: eden_ui::game::Rect,
        rows: Vec<(StringKey, MenuRow)>,
    ) {
        let Some(window) = self.window.as_ref() else {
            return;
        };
        let labels = rows
            .iter()
            .map(|&(key, _)| LabelText::Client(TextSlot::new(key)))
            .collect();
        window.open_menu(tree, bag, at, labels);
        self.menu = Some(SlotMenu {
            item,
            rows: rows.into_iter().map(|(_, r)| r).collect(),
        });
    }
}
