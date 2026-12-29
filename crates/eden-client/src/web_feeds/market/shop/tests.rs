//! The shop on synthetic data (no real player or shop).

use super::*;

const SHOP: &str = r#"{"player":"Synthetic Seller","uuid":"u-1","lastRefresh":5000,
"certified":["Synthetic Seller"],"items":[
{"name":"Ruby","player":"Synthetic Seller","description":"","orderType":0,"quantity":2,
"lastRefresh":1000,"prices":[{"type":1,"quantity":1,"price":3}],"orderDetails":{"pre":true}},
{"name":"","prices":[]}]}"#;

fn ready_market() -> Market {
    let mut m = Market::new();
    m.ready();
    m.take_outgoing();
    m.open_shop();
    m
}

fn event(m: &mut Market, name: &str, data: &str) {
    m.on_event(&format!("[{},{data}]", json_string(name)));
}

/// Catches the shop live before My Shop opens, or not taken from `RefreshShop`
/// (an invalid item kept, `orderDetails` lost), its `refreshShop` not
/// GWToolbox's JSON, or `Refresh` not sending the shop.
#[test]
fn a_refreshed_shop_goes_back_up_as_gwtoolbox_writes_it() {
    let mut off = Market::new();
    off.ready();
    event(&mut off, "RefreshShop", SHOP);
    off.ask_certification();
    off.refresh();
    assert!(!off.shop().is_valid(), "My Shop not opened: ignored");
    assert_eq!(
        off.take_outgoing().len(),
        3,
        "only SocketStarted and the listings"
    );
    let mut m = ready_market();
    m.save_shop();
    assert!(m.take_outgoing().is_empty(), "no uuid: nothing");
    event(&mut m, "RefreshShop", SHOP);
    assert!(m.take_outgoing().is_empty(), "a first shop is only kept");
    let shop = m.shop();
    assert_eq!(shop.uuid, "u-1");
    assert_eq!(shop.items.len(), 1);
    assert!(shop.items[0].pre);
    assert!(shop.is_certified("Synthetic Seller"));
    assert_eq!(shop.last_refresh, 0, "MigrateShop does not take it");
    m.refresh();
    assert_eq!(
        m.take_outgoing(),
        [
            r#"["getAvailableOrders"]"#.to_owned(),
            concat!(
                r#"["refreshShop",{"authCertified":true,"certified":["Synthetic Seller"],"#,
                r#""daybreakOnline":true,"items":[{"description":"","lastRefresh":1000,"#,
                r#""name":"Ruby","orderType":0,"player":"Synthetic Seller","prices":[{"price":3,"#,
                r#""quantity":1,"type":1,"unit":1}],"quantity":2}],"lastRefresh":0,"#,
                r#""player":"Synthetic Seller","uuid":"u-1"}]"#
            )
            .to_owned(),
        ]
    );
}

/// Catches the certification not asked with the uuid, its secret not whispered
/// as `uuid|secret`, an empty one whispered, a new uuid not closing and saving,
/// or a toaster error lost.
#[test]
fn certification_and_shop_errors_follow_the_dead_code() {
    let mut m = ready_market();
    m.ask_certification();
    assert_eq!(m.take_outgoing(), [r#"["askPlayerCertification"]"#]);
    event(&mut m, "RefreshShop", SHOP);
    m.ask_certification();
    assert_eq!(m.take_outgoing(), [r#"["askPlayerCertification","u-1"]"#]);
    event(
        &mut m,
        "ShopCertificationSecret",
        r#"{"uuid":"u-1","secret":"s3"}"#,
    );
    event(
        &mut m,
        "ShopCertificationSecret",
        r#"{"uuid":"u-1","secret":""}"#,
    );
    assert_eq!(m.take_auth_whispers(), ["u-1|s3"]);
    event(
        &mut m,
        "RefreshShop",
        r#"{"uuid":"u-2","player":"Synthetic Seller"}"#,
    );
    let out = m.take_outgoing();
    assert_eq!(
        out.first().map(String::as_str),
        Some(r#"["closeShop","u-2"]"#)
    );
    assert!(
        out.get(1)
            .is_some_and(|s| s.starts_with(r#"["refreshShop",{"#)),
        "{out:?}"
    );
    assert_eq!(m.shop().items.len(), 1, "the items stay");
    event(&mut m, "ToasterError", r#""Shop full""#);
    assert_eq!(m.take_warnings(), ["[Market] Shop full"]);
    m.close_own_shop();
    assert_eq!(m.take_outgoing(), [r#"["closeShop","u-2"]"#]);
    m.closed();
    m.close_own_shop();
    assert!(m.take_outgoing().is_empty(), "not ready: nothing");
}

/// Catches Save not writing the fields (a new item not a sell order of the
/// shop's player), an empty description replacing the old one, Remove not
/// removing, the edit lookup asking for an unlisted name, or `CanSellItem`
/// without a shop.
#[test]
fn the_edit_window_saves_removes_and_looks_up() {
    let mut m = ready_market();
    assert!(!m.can_sell(true, false), "no shop");
    event(&mut m, "RefreshShop", SHOP);
    assert!(m.can_sell(true, false));
    assert!(!m.can_sell(false, false) && !m.can_sell(true, true));
    let mut edit = ShopEdit::for_item(("  Sapphire ", "Blue\n"), None, false, 4);
    assert_eq!(
        (edit.name.as_str(), edit.description.as_str()),
        ("Sapphire", "Blue")
    );
    assert_eq!(edit.price, default_price());
    edit.price.price = -2.0;
    edit.clamp();
    assert!(edit.price.price.abs() < f32::EPSILON);
    edit.price.price = 7.0;
    m.store_item(None, &edit, 99);
    let added = &m.shop().items[1].item;
    assert_eq!(
        (added.player.as_str(), added.order_type),
        ("Synthetic Seller", OrderType::Sell)
    );
    assert_eq!((added.last_refresh, added.quantity), (99, 4));
    assert!(
        m.take_outgoing()
            .iter()
            .all(|o| o.starts_with(r#"["refreshShop""#))
    );
    let mut again = ShopEdit::load(&m.shop().items[1]);
    again.description.clear();
    again.name = "Sapphires".to_owned();
    m.store_item(Some(1), &again, 1);
    assert_eq!(m.shop().items[1].item.name, "Sapphires");
    assert_eq!(m.shop().items[1].item.description, "Blue", "kept");
    m.remove_item(0);
    assert_eq!(m.shop().items.len(), 1);
    // The lookup: a listed name asks for its orders, which then fill it.
    event(&mut m, "GetAvailableOrders", r#"{"Ruby":{"sellWeek":1}}"#);
    m.take_outgoing();
    m.edit_name("Rub");
    assert!(m.take_outgoing().is_empty(), "not listed");
    m.edit_name("Ruby");
    assert_eq!(m.take_outgoing(), [r#"["getItemOrders","Ruby"]"#]);
    event(
        &mut m,
        "GetItemOrders",
        concat!(
            r#"[{"name":"Ruby","player":"Other","lastRefresh":1000,"#,
            r#""prices":[{"type":0,"quantity":1,"price":2}]}]"#
        ),
    );
    assert_eq!(m.edit_orders().1.len(), 1);
    m.edit_name("Ruby");
    assert!(m.take_outgoing().is_empty(), "the same name: once");
    m.edit_closed();
    assert_eq!(m.edit_orders(), ("", &[][..]));
}

/// Catches the market name or description not GWToolbox's rewrite of the
/// decoded strings.
#[test]
fn an_items_listing_text_is_gwtoolboxs_rewrite() {
    let rune = SellItem {
        rune_mod: true,
        ..SellItem::default()
    };
    assert_eq!(
        item_name(rune, "Superior <c=@x>Vigor</c>", "Rune"),
        "Superior Vigor"
    );
    let insc = SellItem {
        inscription: true,
        ..SellItem::default()
    };
    assert_eq!(
        item_name(insc, "", r#"Inscription: "Leaf on the Wind""#),
        "Leaf on the Wind"
    );
    let dye = SellItem {
        dye: true,
        ..SellItem::default()
    };
    assert_eq!(
        item_name(dye, "Vial of Dye [Black]", "Vial of Dye"),
        "Black Dye"
    );
    let weapon = SellItem {
        weapon: true,
        old_school: true,
        ..SellItem::default()
    };
    let desc = "<c=@ItemBasic>Slashing Dmg: 15-22</c>\nDamage +15%\n(Requires 9 Swordsmanship)";
    assert_eq!(
        item_description(weapon, desc),
        "Slashing Dmg: 15-22\n(Requires 9 Swordsmanship)\nDamage +15%\n\
         (Requires 9 Swordsmanship)\nOld School"
    );
    assert_eq!(
        item_description(
            rune,
            "<c=@ItemDull>Value: 100</c>\nInscription: x\n+1 Vigor"
        ),
        "\n+1 Vigor"
    );
    assert_eq!(item_description(SellItem::default(), "anything"), "");
    assert_eq!(strip_tags("a<>b<c>d"), "a<>bd");
}
