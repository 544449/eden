//! The Price Checker's cache, lookups, abbreviation and quote parser.

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]

use std::collections::BTreeSet;

use super::*;
use crate::inventory::{HighDetail, ItemData};

/// The switches on, not in Melandru's Accord.
const ON: PriceSwitches = PriceSwitches {
    trader_value_for_mats: true,
    merchant_price_in_accord: true,
    trader_prices: true,
    melandrus_accord: false,
    loot_values: false,
};

/// A quote body with Bone (`0b0399`), Glob of Ectoplasm (`0b03a2`) and a
/// Superior Vigor rune (`0815af27ea02c2`).
const BODY: &[u8] = br#"{"buy":{"0b0399":{"p":5}},"sell":{"0b0399":{"p":12,"t":1700000000},"0b03a2":{"p":4321.9},"0815af27ea02c2":{"p":1500}}}"#;

fn item(item_type: u8, model_id: u32, codes: Vec<u32>) -> Item {
    let data = ItemData {
        item_type,
        ..ItemData::default()
    };
    let high = HighDetail {
        model_id,
        codes,
        ..HighDetail::default()
    };
    Item::detailed(data, high)
}

#[test]
fn the_price_table_is_gwtoolboxs_and_every_material_slot_has_its_row() {
    assert_eq!(PRICE_INFO.len(), 230);
    let modifiers: BTreeSet<_> = PRICE_INFO.iter().map(|info| info.modifier).collect();
    let ids: BTreeSet<_> = PRICE_INFO.iter().map(|info| info.id).collect();
    assert_eq!((modifiers.len(), ids.len()), (230, 230), "unique keys");
    let named: Vec<_> = (0..=slot::JADEITE_SHARD)
        .filter_map(|s| material_model(s).map(|m| (s, m)))
        .map(|(s, m)| {
            (
                s,
                price_info(material_key(u32::from(m))).expect("a row").name,
            )
        })
        .collect();
    assert_eq!(named.len(), 36, "slots 7 and 28 are unused");
    assert_eq!(named.first(), Some(&(slot::BONE, "Bone")));
    assert!(named.contains(&(slot::IRON_INGOT, "Iron Ingot")));
    assert!(named.contains(&(slot::FEATHER, "Feather")));
    assert!(named.contains(&(slot::GLOB_OF_ECTOPLASM, "Glob of Ectoplasm")));
    assert!(named.contains(&(slot::TEMPERED_GLASS_VIAL, "Tempered Glass Vial")));
    assert_eq!(named.last(), Some(&(slot::JADEITE_SHARD, "Jadeite Shard")));
    assert_eq!((material_model(7), material_model(28)), (None, None));
    assert_eq!(material_model(slot::JADEITE_SHARD + 1), None);
}

#[test]
fn the_prefs_default_to_gwtoolboxs_switches() {
    let mut prefs = OptionsPrefs::new();
    let defaults = PriceSwitches::from_prefs(&prefs, false);
    assert_eq!(
        (
            defaults.trader_value_for_mats,
            defaults.merchant_price_in_accord,
            defaults.trader_prices
        ),
        (false, true, true),
        "GWToolbox: value for mats off, accord on, show_trader_prices on"
    );
    assert!(
        defaults.fetches(),
        "show_trader_prices alone allows the fetch"
    );
    prefs.set(PrefId::Eden(EdenPref::TraderValueForMats), 1);
    prefs.set(PrefId::Eden(EdenPref::MerchantPriceInAccord), 0);
    prefs.set(PrefId::Eden(EdenPref::TraderPrices), 0);
    assert_eq!(
        PriceSwitches::from_prefs(&prefs, true),
        PriceSwitches {
            trader_value_for_mats: true,
            merchant_price_in_accord: false,
            trader_prices: false,
            melandrus_accord: true,
            loot_values: false,
        }
    );
}

/// The Price Checker module off does nothing: every switch reads off, so no
/// lookup asks for the quotes and none is fetched; back on, the switches are
/// as before. Catches the module switch not read.
#[test]
fn the_price_checker_off_prices_nothing() {
    let mut prefs = OptionsPrefs::new();
    prefs.set(PrefId::Eden(EdenPref::TraderValueForMats), 1);
    let on = PriceSwitches::from_prefs(&prefs, true);
    assert!(on.fetches() && on.trader_prices);
    prefs.set(PrefId::Eden(EdenPref::PriceCheckerModule), 0);
    let off = PriceSwitches::from_prefs(&prefs, true);
    assert_eq!(
        off,
        PriceSwitches {
            melandrus_accord: true,
            ..PriceSwitches::default()
        }
    );
    assert!(!off.fetches());
    prefs.set(PrefId::Eden(EdenPref::PriceCheckerModule), 1);
    assert_eq!(PriceSwitches::from_prefs(&prefs, true), on);
}

/// Loot Beacons' gold-value rule: its switch is the module and a tier on
/// (off by default); it alone allows the fetch; a drop is priced by its
/// row (a material by its model, in Melandru's Accord at the merchant's
/// price), and with the switch off answers `None` without a request.
/// **Fails if** the rule's gate or its lookup differ from `GetPriceByItem`.
#[test]
fn loot_values_price_a_drop_behind_the_loot_beacons_switch() {
    let mut prefs = OptionsPrefs::new();
    assert!(!PriceSwitches::from_prefs(&prefs, false).loot_values);
    prefs.set(PrefId::Eden(EdenPref::LootBeaconsEnabled), 1);
    assert!(PriceSwitches::from_prefs(&prefs, false).loot_values);
    let only = PriceSwitches {
        trader_value_for_mats: false,
        trader_prices: false,
        loot_values: true,
        ..ON
    };
    assert!(only.fetches(), "the loot values alone fetch");
    let ecto = item(TYPE_MATERIALS, 930, vec![0x2508_1000]);
    let key = quote_key(&ecto).expect("a material row");
    assert_eq!(key.material, Some(slot::GLOB_OF_ECTOPLASM));
    let mut quotes = TraderQuotes::new();
    quotes.received(BODY).expect("the body");
    assert_eq!(quotes.loot_value(key, ON, 1), None);
    assert!(!quotes.take_request(), "no request while off");
    assert_eq!(quotes.loot_value(key, only, 1), Some(4321));
    let accord = PriceSwitches {
        melandrus_accord: true,
        ..only
    };
    assert_eq!(quotes.loot_value(key, accord, 1), Some(100));
    assert_eq!(quote_key(&item(0, 0, vec![])), None, "no known row");
}

#[test]
fn with_the_switch_off_nothing_is_priced_and_nothing_is_requested() {
    let mut quotes = TraderQuotes::new();
    let off = PriceSwitches {
        trader_value_for_mats: false,
        trader_prices: false,
        ..ON
    };
    assert!(!off.fetches());
    assert_eq!(quotes.trader_sell_price(slot::BONE, off, 1), None);
    let rune = item(0, 0, vec![0x27ea_02c2]);
    assert_eq!(quotes.price_by_item(&rune, 0, off, 1), None);
    let accord = PriceSwitches {
        melandrus_accord: true,
        ..off
    };
    assert_eq!(quotes.trader_sell_price(slot::BONE, accord, 1), None);
    assert!(!quotes.take_request(), "no request while off");
}

#[test]
fn a_stale_cache_asks_once_per_interval_and_the_quotes_answer() {
    let mut quotes = TraderQuotes::new();
    assert_eq!(quotes.trader_sell_price(slot::BONE, ON, 1000), None);
    assert!(quotes.take_request(), "the first lookup asks");
    assert!(!quotes.take_request(), "taken once");
    assert_eq!(quotes.trader_sell_price(slot::BONE, ON, 1001), None);
    assert!(!quotes.take_request(), "in flight: the clock is fresh");

    assert_eq!(quotes.received(BODY), Ok(3));
    assert_eq!(quotes.generation(), 1);
    assert_eq!(quotes.trader_sell_price(slot::BONE, ON, 2000), Some(12));
    assert_eq!(
        quotes.trader_sell_price(slot::GLOB_OF_ECTOPLASM, ON, 2000),
        Some(4321)
    );
    assert_eq!(quotes.trader_sell_price(slot::IRON_INGOT, ON, 2000), None);
    assert_eq!(quotes.trader_sell_price(7, ON, 2000), None, "unused slot");
    assert!(!quotes.take_request());

    let edge = 1000 + REQUEST_INTERVAL_MS;
    assert_eq!(quotes.trader_sell_price(slot::BONE, ON, edge), Some(12));
    assert!(!quotes.take_request(), "exactly one interval is not stale");
    assert_eq!(quotes.trader_sell_price(slot::BONE, ON, edge + 1), Some(12));
    assert!(
        quotes.take_request(),
        "the cache answers while it refreshes"
    );
}

#[test]
fn a_failed_fetch_asks_again_at_the_next_lookup() {
    let mut quotes = TraderQuotes::new();
    quotes.trader_sell_price(slot::BONE, ON, 600_000);
    assert!(quotes.take_request());
    quotes.failed();
    quotes.trader_sell_price(slot::BONE, ON, 600_001);
    assert!(quotes.take_request(), "rewound by one interval");

    // A refused body is not a failed fetch: the clock stands.
    assert_eq!(quotes.received(b"{"), Err(QuoteParseError::Truncated));
    quotes.trader_sell_price(slot::BONE, ON, 600_002);
    assert!(!quotes.take_request());
}

#[test]
fn melandrus_accord_prices_at_the_merchant_without_a_request() {
    let mut quotes = TraderQuotes::new();
    let accord = PriceSwitches {
        melandrus_accord: true,
        ..ON
    };
    assert_eq!(quotes.trader_sell_price(slot::RUBY, accord, 1), Some(250));
    let ecto = item(TYPE_MATERIALS, 930, vec![0x2508_1000]);
    assert_eq!(
        quotes.price_by_item(&ecto, 0, accord, 1),
        Some(ItemPrice {
            price: 100,
            name: None
        })
    );
    assert!(!quotes.take_request());

    let trader = PriceSwitches {
        merchant_price_in_accord: false,
        ..accord
    };
    assert_eq!(quotes.trader_sell_price(slot::RUBY, trader, 1), None);
    assert!(quotes.take_request(), "its switch off: the trader's quote");
}

#[test]
fn merchant_prices_are_gwtoolboxs_fixed_table() {
    let cases = [
        (slot::BONE, 3),
        (slot::IRON_INGOT, 5),
        (slot::WOOD_PLANK, 4),
        (slot::FEATHER, 3),
        (slot::FUR_SQUARE, 10),
        (slot::BOLT_OF_SILK, 15),
        (slot::VIAL_OF_INK, 20),
        (slot::OBSIDIAN_SHARD, 100),
        (slot::JADEITE_SHARD, 100),
        (slot::ONYX_GEMSTONE, 250),
        (17, 30), // SteelIngot
        (0xff, 30),
    ];
    for (material, price) in cases {
        assert_eq!(merchant_sell_price(material), price, "slot {material}");
    }
}

#[test]
fn an_items_mods_are_priced_in_order() {
    let mut quotes = TraderQuotes::new();
    quotes.received(BODY).unwrap();
    // Unknown, then Superior Vigor, then Bone's key: index 0 and 1.
    let armor = item(0, 0, vec![0x1234_5678, 0x27ea_02c2, 0x000b_0399]);
    assert_eq!(
        quotes.price_by_item(&armor, 0, ON, 1),
        Some(ItemPrice {
            price: 1500,
            name: Some("Rune of Superior Vigor")
        })
    );
    assert_eq!(
        quotes.price_by_item(&armor, 1, ON, 1).map(|p| p.price),
        Some(12)
    );
    assert_eq!(quotes.price_by_item(&armor, 2, ON, 1), None);
    let bone = item(TYPE_MATERIALS, 921, vec![]);
    assert_eq!(
        quotes.price_by_item(&bone, 0, ON, 1).map(|p| p.price),
        Some(12)
    );
}

#[test]
fn the_abbreviation_is_encoded_currency_strings() {
    let cases = [
        (0, "0g"),
        (999, "999g"),
        (1000, "1k"),
        (1200, "1.2k"),
        (1234, "1.234k"),
        (10_050, "10.05k"),
        (250_000, "250k"),
    ];
    for (price, text) in cases {
        assert_eq!(abbreviated(price), text, "{price}");
    }
    assert_eq!(trader_value_suffix(1200), " (1.2k)");
    assert!(is_high_price(1001, HIGH_PRICE_THRESHOLD));
    assert!(!is_high_price(1000, HIGH_PRICE_THRESHOLD));
}

#[test]
fn the_parser_takes_the_smallest_body_and_skips_what_it_does_not_know() {
    // `B` + `u…`: the `\u` escapes (an é, a surrogate pair, an `A`).
    const B: char = '\\';
    assert_eq!(parse_quotes(b"{}"), Ok(BTreeMap::new()));
    let body = format!(
        r#" {{ "x" : [ 1, -2.5e3, "a\"\\\/{B}u00e9{B}ud83d{B}ude00", true, false, null, {{"y":[]}} ] ,
        "sell" : {{ "k{B}u0041" : {{ "q" : {{"p": "not this"}}, "p" : 7.99 }}, "e": {{}} }} }} "#
    );
    let prices = parse_quotes(body.as_bytes()).unwrap();
    assert_eq!(prices.get("kA"), Some(&7));
    assert_eq!(prices.get("e"), Some(&0), "no `p`: 0");
    assert_eq!(prices.len(), 2);
    let casts = parse_quotes(br#"{"sell":{"a":{"p":-5},"b":{"p":1e20},"c":{"p":0.5}}}"#).unwrap();
    assert_eq!(
        (casts["a"], casts["b"], casts["c"]),
        (0, u32::MAX, 0),
        "static_cast, saturating"
    );
}

#[test]
fn the_parser_refuses_malformed_bodies() {
    use QuoteParseError::{TooDeep, Truncated, Unexpected, WrongType};
    let cases: [(&[u8], QuoteParseError); 16] = [
        (b"", Truncated),
        (b"  \n", Truncated),
        (br#"{"sell":{"a":{"p":1}}"#, Truncated),
        (br#"{"sell":{"a":{"p":1."#, Truncated),
        (b"{} x", Unexpected),
        (b"[]", Unexpected),
        (br#"{"a":01}"#, Unexpected),
        (br#"{"a":"\x"}"#, Unexpected),
        (b"{\"a\":\"\x01\"}", Unexpected),
        (b"{\"a\":\"\xff\"}", Unexpected),
        (br#"{"a":"\ud83d"}"#, Unexpected),
        (br#"{"a":tru}"#, Unexpected),
        (br#"{"sell":[]}"#, WrongType),
        (br#"{"sell":{"a":1}}"#, WrongType),
        (br#"{"sell":{"a":{"p":"1"}}}"#, WrongType),
        (br#"{"sell":[}"#, Unexpected),
    ];
    for (body, error) in cases {
        assert_eq!(
            parse_quotes(body),
            Err(error),
            "{}",
            String::from_utf8_lossy(body)
        );
    }
    let nested = |levels: usize| {
        let mut body = br#"{"x":"#.to_vec();
        body.extend(std::iter::repeat_n(b'[', levels));
        body.extend(std::iter::repeat_n(b']', levels));
        body.push(b'}');
        parse_quotes(&body)
    };
    assert_eq!(nested(MAX_DEPTH - 1).map(|p| p.len()), Ok(0));
    assert_eq!(nested(MAX_DEPTH), Err(TooDeep));
}

#[test]
fn a_refused_body_keeps_the_prices_and_a_body_without_sell_empties_them() {
    let mut quotes = TraderQuotes::new();
    quotes.received(BODY).unwrap();
    assert_eq!(
        quotes.received(br#"{"sell":{"0b0399":1}}"#),
        Err(QuoteParseError::WrongType)
    );
    assert_eq!((quotes.len(), quotes.generation()), (3, 1));
    assert_eq!(quotes.received(br#"{"buy":{}}"#), Ok(0));
    assert!(quotes.is_empty(), "GWToolbox's clear()");
}

/// One value per listed material, in the salvage
/// section's two lists and order; an unnamed material is neither listed
/// nor asked. Catches a value on the wrong line, a lost order, or a lookup for
/// a material the section leaves out.
#[test]
fn salvage_values_follow_the_salvage_sections_lists() {
    use crate::vendor::craft::{FormulaDef, Material};
    let def = FormulaDef {
        materials: [6, 16, 99, 1, 27]
            .into_iter()
            .map(|element| Material { element, count: 1 })
            .collect(),
        ..FormulaDef::default()
    };
    let name = |e: u32| (e < 41).then_some(0x9000 + e);
    let mut asked = Vec::new();
    let values = salvage_values(&def, name, |m| {
        asked.push(m);
        (m != 16).then_some(u32::from(m) * 100)
    });
    assert_eq!(asked, [6, 16, 1, 27]);
    assert_eq!(values[0], [Some(600), Some(100)], "common: 6, 1");
    assert_eq!(values[1], [None, Some(2700)], "rare: 16 (no quote), 27");
}

/// `EncodedCurrencyString(price, false, …)` (`ItemTooltipModule.cpp`
/// 110–124): gold alone, platinum alone, both (argument kinds 1 and 2), each
/// number string-encoded, terminated. **Fails if** a branch picks the wrong
/// money string or the second argument reuses kind 1.
#[test]
fn the_money_string_splits_platinum_and_gold_as_gwtoolbox() {
    use eden_text::{TERM_FINAL, encode_u32};
    let units = |p| currency_wire(p).expect("validates").units().to_vec();
    let num = |n| encode_u32(n);
    // The template is GWToolbox's word itself.
    let mut gold = vec![0xac2];
    gold.push(0x101);
    gold.extend(num(750));
    gold.push(TERM_FINAL);
    assert_eq!(units(750), gold);
    let mut plat = vec![0xac3];
    plat.push(0x101);
    plat.extend(num(2));
    plat.push(TERM_FINAL);
    assert_eq!(units(2000), plat);
    let mut both = vec![0xac4];
    both.push(0x101);
    both.extend(num(2));
    both.push(0x102);
    both.extend(num(450));
    both.push(TERM_FINAL);
    assert_eq!(units(2450), both);
}

/// The two switches gate their own lookups. Salvage values follow
/// `show_trader_value_for_mats`; the tooltip's prices follow
/// `show_trader_prices`; either one allows the fetch.
#[test]
fn each_switch_gates_its_own_lookup() {
    let rune = item(0, 0, vec![0x27ea_02c2]);
    let prices_only = PriceSwitches {
        trader_value_for_mats: false,
        ..ON
    };
    let mut quotes = TraderQuotes::new();
    assert_eq!(quotes.trader_sell_price(slot::BONE, prices_only, 1), None);
    assert!(
        !quotes.take_request(),
        "salvage values off: no request from them"
    );
    assert_eq!(
        quotes.price_by_item(&rune, 0, prices_only, 1),
        None,
        "no quote yet"
    );
    assert!(
        quotes.take_request(),
        "the tooltip's prices ask for the quotes"
    );
    quotes.received(BODY).expect("parses");
    assert_eq!(
        quotes
            .price_by_item(&rune, 0, prices_only, 2)
            .map(|p| p.price),
        Some(1500)
    );
    let values_only = PriceSwitches {
        trader_prices: false,
        ..ON
    };
    assert_eq!(quotes.price_by_item(&rune, 0, values_only, 2), None);
    assert_eq!(
        quotes.trader_sell_price(slot::BONE, values_only, 2),
        Some(12)
    );
    assert!(values_only.fetches() && prices_only.fetches());
}
