//! The viewer's rules over recorded bodies: no request anywhere.

use super::*;

/// A recorded `/trader_quotes` body's shape (ids GWToolbox's, prices
/// invented): a common and a rare material, a dye, a rune, junk.
const QUOTES: &str = r#"{
  "buy": {
    "0b0399": {"p": 120, "t": 1700000000, "m": "0b0399"},
    "0b03a2": {"p": 4500, "t": 1700000300},
    "0a009224d00a01": {"p": 1500, "t": 1700000100},
    "bad": {"t": 1}
  },
  "sell": {
    "0b03a2": {"p": "5200", "t": "1700000200"},
    "08038225300423": {"p": 2000, "t": 1699999000}
  },
  "updated_at": 1700000300
}"#;

/// The four tabs group [`PRICE_INFO`] as the site does: 11 common
/// materials (per 10), 25 rare, the 11 dyes, the runes and insignias;
/// materials and dyes by name. Fails when rare is every `0b` id (36).
#[test]
fn the_tabs_group_the_items_as_the_site() {
    let common = entries(Tab::Common);
    assert_eq!(common.len(), 11);
    assert!(common.iter().all(|e| e.per == 10));
    assert_eq!(common[0].info.name, "Bolt of Cloth", "sorted by name");
    assert_eq!(entries(Tab::Rare).len(), 25);
    let dyes = entries(Tab::Dyes);
    assert_eq!(dyes.len(), 11);
    assert_eq!(dyes[0].info.name, "Vial of Dye [Black]");
    assert_eq!(dyes[0].dye_colour(), Some(0x0a));
    let runes = entries(Tab::Runes);
    assert_eq!(
        common.len() + 25 + dyes.len() + runes.len(),
        PRICE_INFO.len()
    );
    assert!(runes.iter().all(|e| e.dye_colour().is_none()));
}

/// `/trader_quotes`: both maps, `p` and `t` as numbers or strings, an
/// entry without `p` skipped; the newest stamp; a non-object refused.
#[test]
fn the_quotes_parse_both_maps() {
    let q = parse_quotes(QUOTES.as_bytes()).expect("parses");
    assert_eq!(q.buy.len(), 3, "the priceless entry skipped");
    assert_eq!(
        q.sell.get("0b03a2"),
        Some(&Quote {
            price: 5200,
            time: 1_700_000_200
        })
    );
    assert_eq!(q.latest(), Some(1_700_000_300));
    assert_eq!(parse_quotes(b"[]"), Err(PricesError::WrongShape));
    assert_eq!(parse_quotes(b"{\"buy\":"), Err(PricesError::NotJson));
    assert_eq!(parse_quotes(b"{}"), Ok(Quotes::default()));
}

/// A tab lists only quoted items; the prices read as the site's
/// `abbrPrice`; the `(100k = n)` count.
#[test]
fn rows_prices_and_the_100k_column() {
    let q = parse_quotes(QUOTES.as_bytes()).expect("parses");
    let rare = rows(Tab::Rare, &q);
    assert_eq!(rare.len(), 1);
    assert_eq!((rare[0].buy, rare[0].sell), (Some(4500), Some(5200)));
    assert_eq!(rows(Tab::Runes, &q).len(), 1);
    assert_eq!(rows(Tab::Dyes, &q).len(), 1);
    assert_eq!(abbreviated(120), "120g");
    assert_eq!(abbreviated(999), "999g");
    assert_eq!(abbreviated(2000), "2k");
    assert_eq!(abbreviated(1500), "1.50k");
    assert_eq!(abbreviated(1234), "1.23k");
    assert_eq!(abbreviated(1235), "1.24k");
    assert_eq!(per_100k(120, 10), Some(8333));
    assert_eq!(per_100k(4500, 1), Some(22));
    assert_eq!(per_100k(0, 1), None);
}

/// The history's range: the last 30 days, 30 days earlier, and later only
/// until now. Fails when `later` goes past now.
#[test]
fn the_history_range_moves_by_thirty_days() {
    let now = 1_700_000_000_000;
    let r = HistoryRange::last(now);
    assert_eq!(r.to_ms - r.from_ms, 30 * DAY_MS);
    assert_eq!(r.later(now), None, "not past now");
    let e = r.earlier();
    assert_eq!(e.to_ms, r.from_ms);
    assert_eq!(e.later(now), Some(r));
    assert_eq!(
        history_path("0b03a2", r),
        format!("/pricing_history/0b03a2/{}/{now}", r.from_ms)
    );
}

/// `/pricing_history`: buy and sell lines, oldest first, held out to the
/// range's ends; junk entries skipped; a non-array refused.
#[test]
fn the_history_parses_into_two_held_lines() {
    let range = HistoryRange {
        from_ms: 1_000_000,
        to_ms: 2_000_000,
    };
    let body = br#"[
        {"t": 1500, "p": 90, "m": "0b03a2"},
        {"t": 1200, "p": 80, "m": "0b03a2"},
        {"t": 1300, "p": 99, "m": "0b03a2", "s": 1},
        {"t": 1400, "m": "0b03a2"}
    ]"#;
    let h = parse_history(body, range).expect("parses");
    let buy: Vec<(u64, u32)> = h.buy.iter().map(|p| (p.t, p.price)).collect();
    assert_eq!(buy, [(1000, 80), (1200, 80), (1500, 90), (2000, 90)]);
    let sell: Vec<(u64, u32)> = h.sell.iter().map(|p| (p.t, p.price)).collect();
    assert_eq!(sell, [(1000, 99), (1300, 99), (2000, 99)]);
    assert_eq!(h.price_bounds(), Some((80, 99)));
    assert_eq!(parse_history(b"{}", range), Err(PricesError::WrongShape));
}

/// The checked-in map: sorted (a binary search finds every row), every
/// quoted item has its icon, the dyes share one vial and carry their own
/// colour. Fails on an unsorted map (a row not found).
#[test]
fn the_icon_map_covers_every_quoted_item() {
    assert!(ICONS.windows(2).all(|w| w[0].0 < w[1].0), "sorted, unique");
    for &(id, icon) in &ICONS {
        assert_eq!(known_icon(id), Some(icon), "{id}");
        assert!(PRICE_INFO.iter().any(|p| p.id == id), "{id} is a price id");
    }
    for tab in [Tab::Common, Tab::Rare, Tab::Runes, Tab::Dyes] {
        for e in entries(tab) {
            assert!(
                known_icon(e.info.id).is_some(),
                "{} has no icon",
                e.info.name
            );
        }
    }
    for e in entries(Tab::Dyes) {
        let icon = known_icon(e.info.id).expect("a dye");
        assert_eq!(icon.file, 9383, "the dye vial");
        assert_eq!(
            Some(icon.color),
            e.dye_colour().map(u16::from),
            "{}",
            e.info.name
        );
    }
    assert_eq!(known_icon("nope"), None);
}

/// Each rune's and insignia's icon file is the one the game's own unlock
/// table has for the upgrade with that modifier.
///
/// Fails when a file is off by one.
#[test]
fn the_upgrades_icons_are_the_clients() {
    let Some(cat) = crate::pvp_catalogue::tests::live_catalogue() else {
        return;
    };
    let last = u32::try_from(crate::pvp_catalogue::UNLOCK_COUNT).expect("small");
    for e in entries(Tab::Runes) {
        let ours = known_icon(e.info.id).expect("an icon").file;
        let theirs: Vec<u32> = (1..last)
            .filter(|&i| cat.unlock_codes(i).contains(&e.info.modifier))
            .filter_map(|i| cat.unlock_icon(i))
            .map(|(file, _)| file & 0x7fff_ffff)
            .collect();
        assert!(!theirs.is_empty(), "{} is not in the table", e.info.name);
        assert!(
            theirs.iter().all(|&f| f == ours),
            "{}: {ours}, the game's {theirs:?}",
            e.info.name
        );
    }
}

/// The dev book writes rows in the map's own form, to paste.
#[test]
fn the_dev_icon_book_writes_map_rows() {
    let mut book = IconBook::default();
    book.insert(
        "0b03a2",
        ItemIcon {
            file: 86522,
            color: 0,
            flags: 0x2008_0201,
            material: 0,
        },
    );
    assert_eq!(
        book.write(),
        "    (\"0b03a2\", icon(86522, 0x0, 0x20080201, 0)), // Glob of Ectoplasm
"
    );
    assert_eq!(book.icon(&entries(Tab::Rare)[0]), None, "not learned");
}
