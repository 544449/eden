use super::*;

/// Quote, then buy at it; success resets and plays the trader's sound.
#[test]
fn a_quote_then_a_buy() {
    let mut p = TraderPage::new(service::TRADE_BUY);
    assert_eq!(p.set_list(&[7, 8], &[0, 0]), None, "nothing to cancel");
    assert_eq!(
        p.request_quote(8),
        Some(TransactCommand::Quote {
            service: service::TRADE_BUY,
            item: 8
        })
    );
    assert_eq!(p.request_quote(7), None, "one quote at a time");
    assert!(!p.on_quote(7, 100), "not the asked item");
    assert!(p.on_quote(8, 100));
    assert!(p.can_transact(100));
    assert!(!p.can_transact(99));
    assert_eq!(
        p.transact(),
        Some(TransactCommand::Quoted {
            service: service::TRADE_BUY,
            item: 8,
            price: 100
        })
    );
    assert_eq!(p.on_success(), Some(SOUND_TRADE_SUCCESS));
    assert_eq!(p.rows, [(7, 0), (8, 100)]);
    assert_eq!(p.state, TraderState::Idle);
}

/// The Sell page opens idle; its value list prices rows without a reset;
/// a sale's success prices the row and plays the same sound.
#[test]
fn the_sell_page_prices_rows_and_sounds_on_a_sale() {
    let mut p = TraderPage::opened(service::TRADE_SELL, catalog::COMMON_MATERIALS, 10);
    assert_eq!(p.state, TraderState::Idle);
    let _ = p.request_quote(5);
    assert_eq!(p.set_list(&[5, 6], &[40, 7]), None);
    assert_eq!(p.state, TraderState::QuotePending, "no reset on Sell");
    assert_eq!(p.price_of(6), Some(7));
    assert!(p.on_quote(5, 44));
    let _ = p.transact();
    assert_eq!(p.on_success(), Some(SOUND_TRADE_SUCCESS));
    assert_eq!(p.price_of(5), Some(44));
}

/// The idle reset cancels a held quote (the tab switch's 75).
#[test]
fn a_reset_cancels_a_held_quote() {
    let mut p = TraderPage::new(service::TRADE_SELL);
    let _ = p.reset();
    let _ = p.request_quote(5);
    assert_eq!(
        p.reset(),
        Some(TransactCommand::Cancel {
            service: service::TRADE_SELL
        })
    );
    assert_eq!(p.reset(), None);
}

/// A service error: only while asked; error 10 on a Buy quote
/// drops the row; the error box is the page's; the reset cancels a quote.
#[test]
fn an_error_resets_and_a_gone_item_leaves_the_buy_list() {
    let mut p = TraderPage::opened(service::TRADE_BUY, catalog::DYES, 0);
    let _ = p.set_list(&[7, 8], &[1, 2]);
    assert_eq!(p.on_error(ERROR_ITEM_GONE), None, "idle: ignored");
    let _ = p.request_quote(8);
    assert_eq!(
        p.on_error(ERROR_ITEM_GONE),
        Some(TraderFailure {
            text: error_text(service::TRADE_BUY, ERROR_ITEM_GONE),
            child: BUY_ERROR_CHILD,
            cancel: Some(TransactCommand::Cancel {
                service: service::TRADE_BUY
            }),
        })
    );
    assert_eq!(p.rows, [(7, 1)]);
    let mut s = TraderPage::opened(service::TRADE_SELL, catalog::DYES, 0);
    let _ = s.request_quote(3);
    assert!(s.on_quote(3, 9));
    let _ = s.transact();
    let f = s.on_error(1).expect("a sale waits");
    assert_eq!((f.child, f.cancel), (SELL_ERROR_CHILD, None));
    assert_eq!(s.state, TraderState::Idle);
}

/// 40 items: three checks of 16, 16 and 8; a second pass over the same
/// rows sends nothing, a new row one check.
#[test]
fn price_checks_batch_by_sixteen_once_per_row() {
    let mut p = TraderPage::opened(service::TRADE_SELL, 0, 0);
    let items: Vec<u32> = (1..=40).collect();
    let counts = |c: &[TransactCommand]| -> Vec<u8> {
        c.iter()
            .filter_map(|c| match c {
                TransactCommand::PriceCheck { count, .. } => Some(*count),
                _ => None,
            })
            .collect()
    };
    assert_eq!(counts(&p.price_checks(&items)), [16, 16, 8]);
    assert_eq!(p.price_checks(&items), Vec::new(), "already checked");
    let mut more = items.clone();
    more.push(41);
    assert_eq!(counts(&p.price_checks(&more)), [1]);
    assert_eq!(
        TraderPage::new(service::TRADE_BUY).price_checks(&items),
        Vec::new(),
        "the Buy page checks nothing"
    );
}

/// An item removed or updated on the Sell page: a quoted stack gone (or below
/// the override) cancels; during a sale it is the sale done.
#[test]
fn the_quoted_stack_leaving_resets_the_sell_page() {
    let mut p = TraderPage::opened(service::TRADE_SELL, 0, 10);
    assert!(!p.quote_enabled(Some(9)), "below the override");
    assert!(p.quote_enabled(Some(10)));
    let _ = p.request_quote(5);
    assert_eq!(p.on_inventory(Some(10)), InventoryOutcome::default());
    assert_eq!(
        p.on_inventory(Some(9)).cancel,
        Some(TransactCommand::Cancel {
            service: service::TRADE_SELL
        })
    );
    let _ = p.request_quote(5);
    assert!(p.on_quote(5, 3));
    let _ = p.transact();
    assert_eq!(
        p.on_inventory(None),
        InventoryOutcome {
            cancel: None,
            sound: Some(SOUND_TRADE_SUCCESS)
        }
    );
    assert_eq!(p.state, TraderState::Idle);
}

/// The Sell page's item filter per catalog.
#[test]
fn the_sell_filter_follows_the_catalog() {
    // A dye code: opcode `0x24e` in bits 20..30, the colour in the low bits.
    const RED: &[u32] = &[0x24e << 20 | 5];
    const WHITE: &[u32] = &[0x24e << 20 | 1];
    // A rune: target code `0x25b` with the target in bits 8..18.
    const RUNE: &[u32] = &[0x25b << 20];
    const INSIGNIA: &[u32] = &[0x25b << 20 | 3 << 8];
    let item = |item_type, flags, codes: &'static [u32]| FilterItem {
        item_type,
        flags,
        codes,
    };
    assert!(takes(catalog::DYES, item(10, 0, RED)));
    assert!(
        !takes(catalog::DYES, item(10, 0, WHITE)),
        "colour 1 refused"
    );
    assert!(
        !takes(catalog::DYES, item(10, 0, &[])),
        "no code: colour 14"
    );
    assert!(!takes(catalog::DYES, item(10, 0x100, RED)));
    assert!(takes(catalog::RARE_MATERIALS, item(11, 0x20, &[])));
    assert!(!takes(catalog::RARE_MATERIALS, item(11, 0, &[])));
    assert!(takes(catalog::COMMON_MATERIALS, item(11, 0, &[])));
    assert!(!takes(catalog::COMMON_MATERIALS, item(11, 0x2_0000, &[])));
    assert!(!takes(catalog::COMMON_MATERIALS, item(11, 0x20, &[])));
    assert!(takes(catalog::SCROLLS, item(14, 0, &[])));
    assert!(takes(catalog::TYPE_31, item(31, 0, &[])));
    assert!(takes(catalog::RUNES, item(8, 0, RUNE)));
    assert!(!takes(catalog::RUNES, item(8, 0, INSIGNIA)));
    assert!(!takes(catalog::RUNES, item(8, 0x80_0000, RUNE)));
    assert!(!takes(catalog::RUNES, item(8, 0, &[])), "no code: 0x2e");
    assert!(!takes(0xc, item(11, 0, &[])), "an unnamed catalog refuses");
}

/// The Buy page's scroll catalog help.
#[test]
fn the_scroll_catalog_has_its_own_help() {
    assert_eq!(
        TraderPage::opened(service::TRADE_BUY, catalog::SCROLLS, 0).help(),
        Some(SCROLL_HELP)
    );
    assert_eq!(
        TraderPage::opened(service::TRADE_SELL, catalog::SCROLLS, 0).help(),
        None
    );
    assert_eq!(
        TraderPage::opened(service::TRADE_BUY, catalog::DYES, 0).help(),
        None
    );
}

/// [`PRESELECT_CHILD`] is the inverse of the buttons' order: the id it names
/// for a profession is that profession's button.
#[test]
fn the_preselect_table_names_each_professions_button() {
    for (p, &child) in PRESELECT_CHILD.iter().enumerate() {
        let index = usize::try_from(child - PROFESSION_FIRST_CHILD).expect("a child index");
        assert_eq!(
            usize::from(PROFESSION_BUTTONS[index]),
            p,
            "profession {p} → child {child:#x}"
        );
    }
}

/// A profession filter: the common button shows items with no
/// profession (0 or `0xb`); another shows its own profession's.
#[test]
fn the_profession_filter_shows_matching_rows() {
    use crate::inventory::NO_PROFESSION;
    const MONK: u8 = 3;
    const PARAGON: u8 = 9;
    assert!(shows(PROFESSION_COMMON, 0) && shows(PROFESSION_COMMON, NO_PROFESSION));
    assert!(!shows(PROFESSION_COMMON, MONK));
    assert!(shows(MONK, MONK) && !shows(MONK, PARAGON) && !shows(MONK, NO_PROFESSION));
}

/// Only the rune catalog's Buy page has the buttons. Each list shows every
/// row, then checks the primary's button once (the next list does it again); a
/// click re-filters.
#[test]
fn every_list_preselects_the_primary_profession() {
    const MONK: u8 = 3;
    const RANGER: u8 = 2;
    let mut sell = TraderPage::opened(service::TRADE_SELL, catalog::RUNES, 0);
    sell.check_profession(MONK);
    assert_eq!(sell.profession_filter, None, "no buttons on the Sell page");
    let mut dyes = TraderPage::opened(service::TRADE_BUY, catalog::DYES, 0);
    let _ = dyes.set_list(&[1], &[1]);
    dyes.preselect(Some(MONK));
    assert_eq!(dyes.profession_filter, None, "no buttons for dyes");

    let mut p = TraderPage::opened(service::TRADE_BUY, catalog::RUNES, 0);
    p.preselect(Some(MONK));
    assert_eq!(p.profession_checked, None, "no list yet");
    let _ = p.set_list(&[1, 2], &[10, 20]);
    p.preselect(None);
    assert_eq!(p.profession_filter, None, "the primary is not known: waits");
    p.preselect(Some(MONK));
    assert_eq!(
        (p.profession_checked, p.profession_filter),
        (Some(MONK), Some(MONK))
    );
    assert!(p.row_shown(MONK) && !p.row_shown(RANGER));
    p.check_profession(RANGER);
    p.preselect(Some(MONK));
    assert_eq!(p.profession_filter, Some(RANGER), "once per list");
    let _ = p.set_list(&[1, 2], &[10, 20]);
    assert!(
        p.row_shown(MONK) && p.row_shown(RANGER),
        "a new list shows every row"
    );
    assert_eq!(
        p.profession_checked,
        Some(RANGER),
        "the check stays until the preselect"
    );
    p.preselect(Some(MONK));
    assert_eq!(p.profession_checked, Some(MONK));
}
