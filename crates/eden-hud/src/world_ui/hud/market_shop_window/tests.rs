//! My Shop and the item window on a synthetic shop (no real player).

use super::*;
use crate::world_ui::test_support::plain_1280x800 as tree;

/// The offline market with a synthetic shop of two items.
fn ui_with_shop() -> WorldUi {
    let mut ui = WorldUi::default();
    let m = &mut ui.hud.market_window.local;
    m.open_shop();
    m.on_event(concat!(
        r#"["RefreshShop",{"player":"Synthetic Seller","uuid":"u-1","items":["#,
        r#"{"name":"Ruby","orderType":0,"quantity":2,"lastRefresh":1000,"#,
        r#""description":"Line one\nLine two","#,
        r#""prices":[{"type":1,"quantity":1,"price":3}]},"#,
        r#"{"name":"Opal","orderType":0,"quantity":1,"lastRefresh":1000,"#,
        r#""prices":[{"type":0,"quantity":1,"price":9}]}]}]"#
    ));
    ui
}

fn click(ui: &mut WorldUi, tree: &mut Tree, id: eden_ui::game::FrameId) {
    assert!(
        ui.hud.market_window.on_notify(tree, Notify::Activated(id)),
        "taken"
    );
}

/// Catches My Shop not opening from its button's flag, its rows not the shop's,
/// "Edit" not loading the item, Save not storing the typed name (or replacing
/// the unedited description with its spaced copy), Remove not removing, or
/// Close not hiding it.
#[test]
fn my_shop_edits_saves_and_removes_the_shops_items() {
    let mut ui = ui_with_shop();
    let mut t = tree();
    let mut service = StringService::unavailable();
    ui.market_shop_frame(&mut t, &mut service);
    assert!(ui.hud.market_window.shop.window.is_none(), "not shown yet");
    ui.hud.market_window.shop.show();
    ui.market_shop_frame(&mut t, &mut service);
    let edit0 = {
        let (w, ..) = ui.hud.market_window.shop.window.as_ref().expect("open");
        assert!(w.row(1).is_some() && w.row(2).is_none(), "two rows");
        w.row(0).expect("row")[3]
    };
    click(&mut ui, &mut t, edit0);
    ui.market_shop_frame(&mut t, &mut service);
    let item = ui
        .hud
        .market_window
        .shop
        .item
        .as_ref()
        .expect("the item window");
    let fields = item.window.fields(&mut t);
    assert_eq!(String::from_utf16_lossy(&fields.name), "Ruby");
    assert_eq!((fields.quantity, fields.currency, fields.price), (1, 1, 3));
    item.window
        .set_name(&mut t, &"Rubies".encode_utf16().collect::<Vec<_>>());
    let save = item.window.save;
    click(&mut ui, &mut t, save);
    ui.market_shop_frame(&mut t, &mut service);
    assert!(ui.hud.market_window.shop.item.is_none(), "closed");
    let shop = ui.hud.market_window.local.shop().clone();
    assert_eq!(shop.items[0].item.name, "Rubies");
    assert_eq!(shop.items[0].item.description, "Line one\nLine two", "kept");
    let edit1 = ui
        .hud
        .market_window
        .shop
        .window
        .as_ref()
        .expect("open")
        .0
        .row(1)
        .expect("row")[3];
    click(&mut ui, &mut t, edit1);
    ui.market_shop_frame(&mut t, &mut service);
    let remove = ui
        .hud
        .market_window
        .shop
        .item
        .as_ref()
        .expect("open")
        .window
        .remove;
    click(&mut ui, &mut t, remove.expect("editing: Remove Item"));
    ui.market_shop_frame(&mut t, &mut service);
    assert_eq!(ui.hud.market_window.local.shop().items.len(), 1);
    let close = ui
        .hud
        .market_window
        .shop
        .window
        .as_ref()
        .expect("open")
        .0
        .close;
    click(&mut ui, &mut t, close);
    ui.market_shop_frame(&mut t, &mut service);
    assert!(!ui.hud.market_window.shop.shown() && ui.hud.market_window.shop.window.is_none());
}

/// Catches My Shop or the item window left where they were opened (or with rows
/// fitted to the old screen) when the interface size changes under them, or the
/// item window losing the typed name.
#[test]
fn both_windows_refit_the_screen_when_the_interface_size_changes() {
    use eden_ui::game::{ScaleInputs, UiScale, UiScaleLevel};
    let mut ui = ui_with_shop();
    let mut t = tree();
    let mut service = StringService::unavailable();
    ui.hud.market_window.shop.show();
    ui.market_shop_frame(&mut t, &mut service);
    let add = ui
        .hud
        .market_window
        .shop
        .window
        .as_ref()
        .expect("open")
        .0
        .add;
    click(&mut ui, &mut t, add);
    ui.market_shop_frame(&mut t, &mut service);
    let typed: Vec<u16> = "Typed".encode_utf16().collect();
    let item = ui
        .hud
        .market_window
        .shop
        .item
        .as_ref()
        .expect("the item window");
    item.window.set_name(&mut t, &typed);
    for level in UiScaleLevel::ALL {
        t.set_scale(UiScale::new(
            ScaleInputs::desktop(level),
            &eden_ui::game::test_support::heights(),
            [1280, 800],
        ));
        ui.market_shop_frame(&mut t, &mut service);
        let [sw, sh] = t.scale().screen;
        let shop = &ui.hud.market_window.shop;
        let item = shop.item.as_ref().expect("still open");
        for w in [
            shop.window.as_ref().expect("still open").0.window,
            item.window.window,
        ] {
            let r = t.rect(w).expect("rect");
            assert!(
                r.x >= -1e-3 && r.y >= -1e-3 && r.right() <= sw + 1e-3 && r.bottom() <= sh + 1e-3,
                "{level:?}: {r:?} on {sw} x {sh}"
            );
        }
        assert_eq!(item.window.fields(&mut t).name, typed, "{level:?}");
    }
}

/// Catches the orders column not GWToolbox's: the prompt without a name,
/// "Loading..." before the orders, sell orders before buy orders sorted by
/// currency then price each, the description's lines, or "No active orders
/// found".
#[test]
fn the_item_windows_orders_read_as_gwtoolboxs() {
    let word = |t: EdenText| template(t, Language::ENGLISH);
    let text = |lines: Vec<(String, Option<[u8; 4]>)>| {
        lines.into_iter().map(|(t, _)| t).collect::<Vec<_>>()
    };
    assert_eq!(
        text(order_lines(word, "", &[])),
        ["Enter item name to see market prices"]
    );
    assert_eq!(
        text(order_lines(word, "Ruby", &[])),
        ["Market prices for:", "Ruby", "Loading..."]
    );
    let mut m = Market::new();
    m.on_event(r#"["GetAvailableOrders",{"Ruby":{"sellWeek":1}}]"#);
    m.edit_name("Ruby");
    m.on_event(concat!(
        r#"["GetItemOrders",[{"name":"Ruby","player":"B","orderType":1,"quantity":1,"#,
        r#""lastRefresh":1000,"prices":[{"type":0,"quantity":1,"price":2}]},"#,
        r#"{"name":"Ruby","player":"S2","orderType":0,"quantity":1,"lastRefresh":1000,"#,
        r#""prices":[{"type":0,"quantity":1,"price":9}]},"#,
        r#"{"name":"Ruby","player":"S1","orderType":0,"quantity":2,"lastRefresh":1000,"#,
        r#""description":"a\nb","prices":[{"type":0,"quantity":1,"price":4}]}]]"#
    ));
    let (matched, orders) = m.edit_orders();
    assert_eq!(
        text(order_lines(word, matched, orders)),
        [
            "Market prices for:",
            "Ruby",
            "SELL ORDERS:",
            "S1",
            "a",
            "b",
            "Wants to sell 2 for 4 Platinum",
            "(2 Platinum each)",
            "S2",
            "Wants to sell 1 for 9 Platinum",
            "(9 Platinum each)",
            "BUY ORDERS:",
            "B",
            "Wants to buy 1 for 2 Platinum",
            "(2 Platinum each)",
        ]
    );
    let lone = MarketItem {
        prices: Vec::new(),
        ..orders[0].clone()
    };
    assert_eq!(
        text(order_lines(word, "Ruby", &[lone]))
            .last()
            .map(String::as_str),
        Some("No active orders found")
    );
}

/// Catches the inventory's "Sell Item on GWMarket" listing not opening the item
/// window as a new item (no Remove) with its name, quantity and 5 Platinum for
/// 1, Save not adding it to the shop, or the inventory not told the shop is set
/// up.
#[test]
fn a_listing_from_the_inventory_opens_as_a_new_shop_item() {
    let mut ui = ui_with_shop();
    let mut t = tree();
    let mut service = StringService::unavailable();
    ui.market_shop_frame(&mut t, &mut service);
    assert!(ui.inventory_host.market_shop(), "the shop is set up");
    let edit = ShopEdit::for_item(("Iron Sword", "Slashing Dmg: 6-12"), None, false, 1);
    ui.inventory_host.queue_market_listing(edit);
    ui.market_shop_frame(&mut t, &mut service);
    assert!(
        ui.hud.market_window.shop.window.is_none(),
        "My Shop stays closed"
    );
    let item = ui
        .hud
        .market_window
        .shop
        .item
        .as_ref()
        .expect("the item window");
    assert!(
        item.index.is_none() && item.window.remove.is_none(),
        "a new item"
    );
    let fields = item.window.fields(&mut t);
    assert_eq!(String::from_utf16_lossy(&fields.name), "Iron Sword");
    assert_eq!((fields.quantity, fields.currency, fields.price), (1, 0, 5));
    let save = item.window.save;
    click(&mut ui, &mut t, save);
    ui.market_shop_frame(&mut t, &mut service);
    let shop = ui.hud.market_window.local.shop();
    assert_eq!(shop.items.len(), 3);
    assert_eq!(shop.items[2].item.name, "Iron Sword");
}

/// The shop list reordered under an edit of "Opal" ("Ruby" taken out and
/// listed again at the end): the edit follows "Opal" (found again by name
/// and price) and Save stores into it. Catches Save going to the old place (now
/// "Ruby").
#[test]
fn a_reordered_shop_keeps_the_edit_on_its_listing() {
    let mut ui = ui_with_shop();
    let mut t = tree();
    let mut service = StringService::unavailable();
    ui.hud.market_window.shop.show();
    ui.market_shop_frame(&mut t, &mut service);
    let edit1 = ui
        .hud
        .market_window
        .shop
        .window
        .as_ref()
        .expect("open")
        .0
        .row(1)
        .expect("row")[3];
    click(&mut ui, &mut t, edit1);
    ui.market_shop_frame(&mut t, &mut service);
    let local = &mut ui.hud.market_window.local;
    let ruby = ShopEdit::load(&local.shop().items[0]);
    local.remove_item(0);
    local.store_item(None, &ruby, 2000);
    let item = ui.hud.market_window.shop.item.as_ref().expect("still open");
    item.window
        .set_name(&mut t, &"Opals".encode_utf16().collect::<Vec<_>>());
    let save = item.window.save;
    click(&mut ui, &mut t, save);
    ui.market_shop_frame(&mut t, &mut service);
    let names: Vec<_> = ui
        .hud
        .market_window
        .local
        .shop()
        .items
        .iter()
        .map(|i| i.item.name.clone())
        .collect();
    assert_eq!(names, ["Opals", "Ruby"]);
}

/// The edited listing gone from the shop list: the item window closes and
/// saves nothing. Catches the edit saving over the listing now at its old
/// place.
#[test]
fn a_listing_gone_from_the_shop_closes_the_edit_unsaved() {
    let mut ui = ui_with_shop();
    let mut t = tree();
    let mut service = StringService::unavailable();
    ui.hud.market_window.shop.show();
    ui.market_shop_frame(&mut t, &mut service);
    let edit0 = ui
        .hud
        .market_window
        .shop
        .window
        .as_ref()
        .expect("open")
        .0
        .row(0)
        .expect("row")[3];
    click(&mut ui, &mut t, edit0);
    ui.market_shop_frame(&mut t, &mut service);
    ui.hud.market_window.local.remove_item(0);
    let item = ui.hud.market_window.shop.item.as_ref().expect("still open");
    let save = item.window.save;
    click(&mut ui, &mut t, save);
    ui.market_shop_frame(&mut t, &mut service);
    assert!(ui.hud.market_window.shop.item.is_none(), "closed");
    let shop = ui.hud.market_window.local.shop();
    assert_eq!(shop.items.len(), 1);
    assert_eq!(shop.items[0].item.name, "Opal", "nothing saved over it");
}
