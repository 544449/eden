//! Every item list's hovered slot or row yields
//! that item's tip through the inventory host's one item tip
//! (`InventoryHost::hover_tip`). The items are invented ids.

use eden_client::inventory::naming::NoTables;
use eden_client::inventory::{BagSlot, PLAYER_INVENTORY_KIND, bag_type};
use eden_client::ui_strings::StringService;
use eden_client::vendor::trader;
use eden_link::game::{ItemDetailLow, ItemMessage};
use eden_ui::game::{GameInput, Rect, Tree};

use super::VendorHost;
use eden_feeds::inventory_feed::InventoryHost;

use crate::world_ui::test_support::stepped_1280x800 as tree;
use eden_feeds::inventory_feed::TipItems;

const INV: u16 = 1;
const PANE_BAG: u16 = 7;
const FIRST: u32 = 0x41;
const SECOND: u32 = 0x42;

fn detail(item: u32) -> ItemMessage {
    ItemMessage::DetailLow(ItemDetailLow {
        item,
        file_id: 1,
        item_type: 2,
        material: 0,
        field_22: 0,
        formula: 0,
        salvageable: 0,
        flags: 0,
        value: 0,
    })
}

/// The inventory host knowing the two items (a merchant's stock is
/// detailed, not placed).
fn items(t: &mut Tree) -> InventoryHost {
    let mut h = InventoryHost::default();
    h.pump(t, None, vec![detail(FIRST), detail(SECOND)]);
    h
}

/// Moves the pointer over `area` row by row (4-unit steps) until `probe`
/// holds; whether it did.
fn hover_until(t: &mut Tree, area: Rect, mut probe: impl FnMut(&mut Tree) -> bool) -> bool {
    let mut y = area.y + 1.0;
    while y < area.y + area.h {
        let mut x = area.x + 1.0;
        while x < area.x + area.w {
            t.input(GameInput::PointerMoved([x, y]));
            if probe(t) {
                return true;
            }
            x += 4.0;
        }
        y += 4.0;
    }
    false
}

/// Opens `host`'s window on `inv`, hovers its first row, and passes the
/// row's tip to the inventory host: the item the tip shows.
fn hovered_tip(t: &mut Tree, host: &mut VendorHost, inv: &mut InventoryHost) -> Vec<u32> {
    let mut service = StringService::unavailable();
    host.frame(t, None, &mut service, inv, |_| None, &NoTables);
    let window = host.window.as_ref().expect("the window").window;
    let area = t.rect(window).expect("its rect");
    assert!(
        hover_until(t, area, |t| host.tip_item(t).is_some()),
        "no row yields a tip"
    );
    let owner = host.tip_item(t);
    assert!(matches!(owner, Some((TipItems::One(_), _))), "{owner:?}");
    inv.hover_tip(t, &mut service, owner, &NoTables);
    inv.tip_item_ids()
}

/// The first row's item of the merchant's Buy page, a trader's (dyes) and
/// the rune trader's (its profession buttons over the rows). Fails when the
/// host's `tip_item` answers `None`.
#[test]
fn a_buy_page_row_yields_its_item_tip() {
    for (page, catalog) in [
        ("merchant", None),
        ("trader", Some(trader::catalog::DYES)),
        ("rune trader", Some(trader::catalog::RUNES)),
    ] {
        let mut t = tree();
        let mut inv = items(&mut t);
        let mut host = VendorHost::default();
        match catalog {
            Some(catalog) => host.seed_shot_trader(vec![FIRST, SECOND], catalog),
            None => host.seed_shot(vec![FIRST, SECOND]),
        }
        assert_eq!(hovered_tip(&mut t, &mut host, &mut inv), [FIRST], "{page}");
    }
}

/// The storage window's pane: its first slot's item, through the same tip.
/// Fails when `hovered_item` lacks the storage branch.
#[test]
fn a_storage_slot_yields_its_item_tip() {
    let mut t = tree();
    let mut inv = InventoryHost::default();
    inv.pump(
        &mut t,
        None,
        vec![
            ItemMessage::Create {
                inventory: INV,
                kind: PLAYER_INVENTORY_KIND,
            },
            ItemMessage::AddBag {
                inventory: INV,
                bag_type: bag_type::STORAGE,
                index: 8,
                bag_id: PANE_BAG,
                slots: 20,
                item: 0,
            },
            detail(FIRST),
            ItemMessage::Place {
                moved: false,
                inventory: INV,
                item: FIRST,
                bag_id: PANE_BAG,
                slot: 0,
            },
        ],
    );
    assert!(inv.toggle_storage(&mut t), "the window opens");
    assert_eq!(inv.open_storage_pane(), Some(BagSlot(8).0));
    let mut service = StringService::unavailable();
    let area = Rect::new(0.0, 0.0, 1280.0, 800.0);
    let found = hover_until(&mut t, area, |t| {
        inv.hover_tip(t, &mut service, None, &NoTables);
        !inv.tip_item_ids().is_empty()
    });
    assert!(found, "no storage slot yields a tip");
    assert_eq!(inv.tip_item_ids(), [FIRST]);
}
