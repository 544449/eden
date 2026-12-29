//! The market's rules over literal events: no socket.

use std::time::{Duration, Instant};

use super::*;

const ORDER: &str = r#"{"name":"Ecto","player":"Seller","description":"fast","orderType":0,"quantity":10,"lastRefresh":1700000000123,"prices":[{"type":0,"quantity":10,"price":95},{"type":1,"quantity":0,"price":0}],"weaponDetails":{"attribute":"Tactics","requirement":25,"inscription":true}}"#;

fn order() -> MarketItem {
    MarketItem::from_value(&json::parse(ORDER).expect("json")).expect("an object")
}

/// `MarketItem::FromJson`: fields, invalid prices dropped, `lastRefresh`
/// in seconds, `requirement & 0xf`, `unit` over `quantity`.
#[test]
fn an_order_parses_as_gwtoolbox_reads_it() {
    let o = order();
    assert_eq!(
        (o.name.as_str(), o.player.as_str(), o.description.as_str()),
        ("Ecto", "Seller", "fast")
    );
    assert_eq!(
        (o.order_type, o.quantity, o.last_refresh),
        (OrderType::Sell, 10, 1_700_000_000)
    );
    assert_eq!(
        o.prices,
        [Price {
            currency: Currency::Platinum,
            quantity: 10.0,
            price: 95.0
        }],
        "the empty price is dropped"
    );
    assert_eq!(
        o.weapon,
        Some(WeaponDetails {
            attribute: "Tactics".to_owned(),
            requirement: 9,
            inscribable: true
        })
    );
    assert!(o.is_valid());
    assert!((o.price_per() - 9.5).abs() < f32::EPSILON);
    let unit = Price::from_value(
        &json::parse(r#"{"type":2,"quantity":3,"unit":1.5,"price":4}"#).expect("json"),
    );
    assert_eq!(
        unit,
        Price {
            currency: Currency::Zkeys,
            quantity: 1.5,
            price: 4.0
        }
    );
    assert_eq!(
        MarketItem::from_value(&json::parse("[1]").expect("json")),
        None
    );
    assert!(
        !MarketItem::from_value(&json::parse("{}").expect("json"))
            .expect("object")
            .is_valid()
    );
}

/// On connect: `SocketStarted`, the listings, then the search made while
/// offline; later searches go at once; the auto refresh asks again each
/// interval.
///
/// Fails when the pending search is dropped on connect.
#[test]
fn connecting_asks_for_the_listings_and_the_pending_search() {
    let mut m = Market::new();
    m.search("Ecto");
    m.refresh();
    assert!(
        m.take_outgoing().is_empty(),
        "nothing goes before the session is ready"
    );
    m.ready();
    assert_eq!(
        m.take_outgoing(),
        [
            r#"["SocketStarted"]"#,
            r#"["getAvailableOrders"]"#,
            r#"["getItemOrders","Ecto"]"#
        ]
    );
    m.search("Zaishen \"Key\"");
    assert_eq!(
        m.take_outgoing(),
        [r#"["getItemOrders","Zaishen \"Key\""]"#]
    );
    let prefs = MarketPrefs::default();
    m.tick(Duration::from_secs(59), &prefs);
    assert!(m.take_outgoing().is_empty(), "expected none");
    m.tick(Duration::from_secs(1), &prefs);
    assert_eq!(m.take_outgoing(), [r#"["getAvailableOrders"]"#]);
    let manual = MarketPrefs {
        auto_refresh: false,
        ..prefs
    };
    m.tick(Duration::from_secs(60), &manual);
    assert!(m.take_outgoing().is_empty(), "expected none");
    m.closed();
    m.search("Ruby");
    assert!(m.take_outgoing().is_empty(), "expected none");
}

/// The three events fill the state; another item's orders and unknown
/// events change nothing.
///
/// Fails when another item's orders are accepted.
#[test]
fn events_fill_the_listings_and_the_viewed_orders() {
    let mut m = Market::new();
    m.on_event(
        r#"["GetAvailableOrders",{"Ruby":{"sellWeek":2,"buyWeek":1},"Ecto":{"sellWeek":5}}]"#,
    );
    assert_eq!(
        m.available,
        [
            AvailableItem {
                name: "Ecto".to_owned(),
                sell_orders: 5,
                buy_orders: 0
            },
            AvailableItem {
                name: "Ruby".to_owned(),
                sell_orders: 2,
                buy_orders: 1
            },
        ],
        "by name"
    );
    m.search("Ruby");
    m.on_event(&format!(r#"["GetItemOrders",[{ORDER}]]"#));
    assert!(m.current_orders.is_empty(), "the orders of another item");
    m.search("Ecto");
    m.on_event(&format!(r#"["GetItemOrders",[{ORDER}]]"#));
    assert_eq!(m.current_orders, [order()]);
    m.on_event(&format!(r#"["GetLastItems",[{ORDER},{ORDER}]]"#));
    assert_eq!(m.last_items.len(), 2);
    for junk in [
        "",
        "{}",
        "[]",
        "[1]",
        r#"["ShopCertificationSecret",{"secret":"s","uuid":"u"}]"#,
    ] {
        m.on_event(junk);
    }
    m.on_event(r#"["GetAvailableOrders",[]]"#);
    assert!(m.available.is_empty(), "a non-object clears the listings");
    assert_eq!(m.current_orders.len(), 1);
}

/// The purchase report follows the player's click and their whisper to that
/// seller within 60 s, once; the gameplay switch off sends nothing.
///
/// Fails when the report skips the click window check.
#[test]
fn a_purchase_report_needs_the_click_and_the_whisper() {
    let t0 = Instant::now();
    let mut m = Market::new();
    let o = order();
    assert_eq!(m.whisper_sent("Seller", t0, true), None, "no click");
    assert_eq!(m.contact(&o, t0), "Seller");
    assert_eq!(m.whisper_sent("Someone", t0, true), None);
    assert_eq!(
        m.whisper_sent("Seller", t0 + Duration::from_secs(5), true)
            .as_deref(),
        Some(r#"{"name":"Ecto","orderType":0,"price":{"price":95,"quantity":10,"type":0}}"#)
    );
    assert_eq!(
        m.whisper_sent("Seller", t0 + Duration::from_secs(6), true),
        None,
        "once"
    );

    m.contact(&o, t0);
    assert_eq!(
        m.whisper_sent("Seller", t0 + PURCHASE_WINDOW, true),
        None,
        "too late"
    );
    m.contact(&o, t0);
    assert_eq!(m.whisper_sent("Seller", t0, false), None, "the switch off");
    assert_eq!(
        m.whisper_sent("Seller", t0, true),
        None,
        "the click was used"
    );
}

/// An item's page is its name, encoded, under the market's site: no space or
/// quote is left for the link opener to refuse. Catches a raw space, or an
/// apostrophe passed through.
#[test]
fn an_item_s_page_is_its_encoded_name() {
    assert_eq!(
        item_site("Oppressor's Bow"),
        "https://gwmarket.net/item/Oppressor%27s%20Bow"
    );
}

/// **the Options rows reach the market's prefs**: at their
/// defaults GWToolbox's (auto-refresh on, 60 s); each row moves its own
/// field, the interval kept to the slider's 30–300 s. Fails on a row wired to
/// the wrong field or a default that differs.
#[test]
fn the_options_rows_reach_the_market_prefs() {
    use crate::options::{EdenPref as P, OptionsPrefs, PrefId};
    let prefs = OptionsPrefs::new();
    let base = MarketPrefs::from_prefs(|p| prefs.get(PrefId::Eden(p)));
    assert_eq!(base, MarketPrefs::default());
    let off = MarketPrefs::from_prefs(|p| match p {
        P::MarketAutoRefresh => 0,
        _ => prefs.get(PrefId::Eden(p)),
    });
    assert!(!off.auto_refresh && off.refresh_interval == base.refresh_interval);
    let at = |secs| {
        MarketPrefs::from_prefs(|p| match p {
            P::MarketRefreshInterval => secs,
            _ => prefs.get(PrefId::Eden(p)),
        })
    };
    assert_eq!(at(120).refresh_interval, Duration::from_secs(120));
    assert!(at(120).auto_refresh);
    assert_eq!(at(5).refresh_interval, Duration::from_secs(30));
    assert_eq!(at(9_999).refresh_interval, Duration::from_secs(300));
}
