//! The item menu's "Sell Item on GWMarket" on synthetic items.

use eden_client::inventory::naming::NoTables;
use eden_client::inventory::{PLAYER_INVENTORY_KIND, bag_type};
use eden_client::qol::storage_move::NOT_TRADABLE;
use eden_client::ui_strings::StringService;
use eden_link::game::{ItemDetailLow, ItemMessage};

use super::InventoryHost;

const INV: u16 = 1;
const BACKPACK: u16 = 5;
const OPEN: u32 = 0x40;
const BOUND: u32 = 0x41;

fn detail(item: u32, flags: u32) -> ItemMessage {
    ItemMessage::DetailLow(ItemDetailLow {
        item,
        file_id: 1,
        item_type: 27,
        material: 0,
        field_22: 0,
        formula: 10,
        salvageable: 0,
        flags,
        value: 0,
    })
}

fn place(item: u32, slot: u8) -> ItemMessage {
    ItemMessage::Place {
        moved: false,
        inventory: INV,
        item,
        bag_id: BACKPACK,
        slot,
    }
}

/// A backpack with the tradable [`OPEN`] and the untradable [`BOUND`].
fn shop_host() -> (eden_ui::game::Tree, InventoryHost) {
    let mut t = eden_ui::game::test_support::tree([1280, 800]);
    let mut h = InventoryHost::default();
    h.pump(
        &mut t,
        None,
        vec![
            ItemMessage::Create {
                inventory: INV,
                kind: PLAYER_INVENTORY_KIND,
            },
            ItemMessage::AddBag {
                inventory: INV,
                bag_type: bag_type::INVENTORY,
                index: 0,
                bag_id: BACKPACK,
                slots: 20,
                item: 0,
            },
            detail(OPEN, 0),
            detail(BOUND, NOT_TRADABLE),
            place(OPEN, 0),
            place(BOUND, 1),
        ],
    );
    (t, h)
}

/// `CanSellItem`: the row needs My Shop set up and a tradable item, and a
/// picked item is dropped once it can no longer be sold.
/// **Fails if** the row is offered without a shop or for an untradable
/// item, or a pending item outlives the shop.
#[test]
fn sell_on_market_needs_a_shop_and_a_tradable_item() {
    let (_, mut h) = shop_host();
    assert!(!h.can_sell_on_market(OPEN), "no shop yet");
    h.set_market_shop(true);
    assert!(h.can_sell_on_market(OPEN));
    assert!(!h.can_sell_on_market(BOUND));
    h.market_sell.add(OPEN);
    assert!(h.market_sell_pending());
    h.set_market_shop(false);
    let mut service = StringService::unavailable();
    h.market_sell_frame(&mut service, &NoTables, &|_| None, false);
    assert!(
        !h.market_sell_pending(),
        "dropped once it can no longer be sold"
    );
    assert!(h.take_market_listing().is_none());
}

/// "Search on GWMarket" (`DrawItemContextMenu` 2452): the row needs the
/// switch and a tradable item. **Fails if** the row shows with the switch
/// off or for an untradable item.
#[test]
fn search_on_market_needs_the_switch_and_a_tradable_item() {
    let (_, mut h) = shop_host();
    let searches = |h: &InventoryHost, item| {
        let mut rows = Vec::new();
        h.item_menu_rows(item, &mut rows);
        rows.iter()
            .filter(|(_, r)| matches!(r, super::MenuRow::MarketSearch))
            .count()
    };
    assert_eq!(searches(&h, OPEN), 0, "the switch off");
    h.features.market_search = true;
    assert_eq!(searches(&h, OPEN), 1);
    assert_eq!(searches(&h, BOUND), 0, "untradable");
}
