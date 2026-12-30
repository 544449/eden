use super::*;

/// The quantity frame: the top arrow adds one up to the maximum, the bottom
/// one takes one off and wraps from 1 to the maximum; a set value of 0 or
/// past the maximum is the maximum.
#[test]
fn the_quantity_spinner_steps_and_wraps_down_to_the_maximum() {
    assert_eq!(quantity_spin(3, 1, 10, true), 4);
    assert_eq!(quantity_spin(10, 1, 10, true), 10, "stays at the maximum");
    assert_eq!(quantity_spin(3, 1, 10, false), 2);
    assert_eq!(quantity_spin(1, 1, 10, false), 10, "wraps");
    assert_eq!(quantity_set(0, 1, 250), 250);
    assert_eq!(quantity_set(999, 1, 250), 250);
    assert_eq!(quantity_set(7, 5, 250), 5, "a multiple of the step");
}

/// Typing: an empty edit and 0 read as 0, so the set rule makes them the
/// maximum; a number past `u32` reads as the most, also the maximum.
#[test]
fn an_empty_or_zero_quantity_typed_is_the_maximum() {
    let t = |s: &str| quantity_typed(&s.encode_utf16().collect::<Vec<_>>());
    assert_eq!(quantity_set(t(""), 1, 40), 40);
    assert_eq!(quantity_set(t("0"), 1, 40), 40);
    assert_eq!(quantity_set(t("12"), 1, 40), 12);
    assert_eq!(t("9999999999"), u32::MAX);
    assert_eq!(quantity_set(t("9999999999"), 1, 40), 40);
}

/// The gold: twice the factor times the value, rounded half away.
#[test]
fn buy_price_is_twice_the_factored_value() {
    assert_eq!(buy_unit_price(1.0, 50), 100);
    assert_eq!(buy_unit_price(1.25, 3), 8, "7.5 rounds up");
    assert_eq!(buy_unit_price(0.0, 50), 0);
    assert_eq!(sell_unit_price(37), 37, "no factor on a sale");
}

/// The item frame: coloured names; counted with an override.
#[test]
fn name_flags_count_only_with_an_override() {
    assert_eq!(name_flags(0), NAME_FLAGS);
    assert_eq!(name_flags(10), NAME_FLAGS_COUNTED);
    let colour = crate::inventory::naming::flag::COLOUR;
    let count = crate::inventory::naming::flag::COUNT;
    assert_eq!(NAME_FLAGS & (colour | count), colour);
    assert_eq!(NAME_FLAGS_COUNTED & (colour | count), colour | count);
}

/// The quantity: the cap by flag, the affordable floor of 1, the box
/// shown only past one.
#[test]
fn buy_quantity_caps_and_floors() {
    assert_eq!(
        buy_quantity(100, 5_000, 0),
        BuyQuantity {
            max: BUY_MAX_SINGLE,
            shown: true
        }
    );
    assert_eq!(
        buy_quantity(100, 5_000, FLAG_BUY_250),
        BuyQuantity {
            max: 50,
            shown: true
        }
    );
    assert_eq!(
        buy_quantity(100, 50, 0),
        BuyQuantity {
            max: 1,
            shown: false
        }
    );
    assert_eq!(buy_quantity(0, 0, FLAG_BUY_250).max, BUY_MAX_STACKED);
    assert!(can_afford(100, 100));
    assert!(!can_afford(101, 100));
}

/// The error text: the table, service 2's split and the fallback.
#[test]
fn error_texts_follow_the_table() {
    assert_eq!(error_text(service::BUY, 1), 0xe593);
    assert_eq!(error_text(8, 2), 0x409);
    assert_eq!(error_text(0, 2), 0xe592);
    assert_eq!(error_text(service::BUY, 2), 0x43c);
    assert_eq!(error_text(service::SELL, 13), 0x43c);
    assert_eq!(error_text(service::SELL, 19), 0x445);
}

/// Sell: a plain item sells at once.
#[test]
fn only_marked_items_confirm_a_sale() {
    assert!(!sell_needs_confirm(0, false, false, 0));
    assert!(sell_needs_confirm(0x10, false, false, 0));
    assert!(sell_needs_confirm(0, true, false, 0));
    assert!(sell_needs_confirm(0, false, false, 5));
}

/// `196`, `132`, `202 BUY`, `202 SELL`: a new window with two tabs; the
/// stock goes to the first.
fn opened() -> VendorSession {
    let mut s = VendorSession::default();
    assert_eq!(s.apply(ServiceUpdate::Begin { agent: 9 }), None);
    assert_eq!(s.apply(ServiceUpdate::Items(vec![101, 102])), None);
    assert_eq!(
        s.apply(ServiceUpdate::Inventory {
            service: service::BUY,
            factor: 1.0
        }),
        Some(VendorEvent::Page {
            index: 0,
            new: true
        })
    );
    assert_eq!(
        s.apply(ServiceUpdate::Inventory {
            service: service::SELL,
            factor: 1.0
        }),
        Some(VendorEvent::Page {
            index: 1,
            new: false
        })
    );
    s
}

/// A list sent before the session's begin still reaches its page; a list taken
/// for another page does not reach the next merchant's. **Fails if** the begin
/// empties the gathered list, or [`VendorSession::take_gathered`] leaves it.
#[test]
fn a_gathered_list_goes_to_one_page_only() {
    let buy = |s: &mut VendorSession| {
        s.apply(ServiceUpdate::Inventory {
            service: service::BUY,
            factor: 1.0,
        });
        s.pages().last().map(|p| p.items.clone())
    };
    let mut s = VendorSession::default();
    s.gather(&[7, 8]);
    s.apply(ServiceUpdate::Begin { agent: 9 });
    assert_eq!(buy(&mut s), Some(vec![7, 8]));
    s.gather(&[1, 2]);
    assert_eq!(s.take_gathered(), [1, 2]);
    s.apply(ServiceUpdate::Begin { agent: 9 });
    s.apply(ServiceUpdate::Items(vec![101]));
    assert_eq!(buy(&mut s), Some(vec![101]));
}

#[test]
fn pages_follow_the_service_messages() {
    let s = opened();
    assert_eq!(s.agent(), Some(9));
    assert_eq!(s.pages()[0].items, [101, 102]);
    assert_eq!(s.pages()[1].items, []);
}

/// A buy waits for its answer; the success plays the Buy sound once.
#[test]
fn a_buy_waits_for_its_reply() {
    let mut s = opened();
    assert_eq!(
        s.buy(0, 101, 3, 50),
        Some(TransactCommand::Buy {
            item: 101,
            quantity: 3,
            gold: 300
        })
    );
    assert_eq!(s.buy(0, 999, 1, 50), None, "not in the stock");
    assert_eq!(s.buy(1, 101, 1, 50), None, "not a Buy page");
    let ok = ServiceUpdate::Success {
        service: service::BUY,
    };
    assert_eq!(
        s.apply(ok.clone()),
        Some(VendorEvent::Succeeded {
            service: service::BUY,
            sound: Some(SOUND_BUY_SUCCESS)
        })
    );
    assert_eq!(s.apply(ok), None, "nothing waits any more");
}

/// A sale's error shows its text and clears the wait.
#[test]
fn a_sale_error_shows_its_text() {
    let mut s = opened();
    assert_eq!(
        s.sell(1, 55, (2, 5), 10),
        Some(TransactCommand::Sell {
            item: 55,
            quantity: 2,
            gold: 20,
            whole: false
        })
    );
    assert_eq!(
        s.apply(ServiceUpdate::Error {
            service: service::SELL,
            error: 3
        }),
        Some(VendorEvent::Failed {
            service: service::SELL,
            text: 0x43b
        })
    );
    assert!(!s.pages()[1].pending);
}

/// A closed window drops its pages; the next session opens anew.
#[test]
fn closing_drops_the_pages_and_keeps_the_agent() {
    let mut s = opened();
    s.close();
    assert_eq!(s.pages(), []);
    assert_eq!(s.agent(), Some(9));
    s.apply(ServiceUpdate::Begin { agent: 4 });
    assert_eq!(
        s.apply(ServiceUpdate::Inventory {
            service: service::BUY,
            factor: 1.0
        }),
        Some(VendorEvent::Page {
            index: 0,
            new: true
        })
    );
}

/// `196`, `205 TRADE_BUY`, `132` + `249` + `134`: a trader page with its
/// list; `247` answers the asked quote.
#[test]
fn a_trader_page_lists_and_quotes() {
    let mut s = VendorSession::default();
    s.apply(ServiceUpdate::Begin { agent: 3 });
    assert_eq!(
        s.apply(ServiceUpdate::Trade {
            service: service::TRADE_BUY,
            catalog: trader::catalog::DYES,
            count: 0,
        }),
        Some(VendorEvent::Page {
            index: 0,
            new: true
        })
    );
    s.apply(ServiceUpdate::Items(vec![21, 22]));
    s.apply(ServiceUpdate::Values(vec![0, 0]));
    assert_eq!(
        s.apply(ServiceUpdate::ValueListFinalize {
            service: service::TRADE_BUY
        }),
        Some(VendorEvent::Traded)
    );
    let t = s.trader_mut(service::TRADE_BUY).expect("trader page");
    assert_eq!(t.rows, [(21, 0), (22, 0)]);
    assert!(t.request_quote(22).is_some());
    assert_eq!(
        s.apply(ServiceUpdate::Quote {
            item: 22,
            price: 450
        }),
        Some(VendorEvent::Traded)
    );
    assert_eq!(s.trader_mut(service::TRADE_BUY).map(|t| t.price), Some(450));
}

/// `198` on a trader page goes to the page,
/// not to the merchant's pending bit: the box text and the quote's cancel.
#[test]
fn a_trader_error_shows_the_box_and_cancels_the_quote() {
    let mut s = VendorSession::default();
    s.apply(ServiceUpdate::Begin { agent: 3 });
    s.apply(ServiceUpdate::Trade {
        service: service::TRADE_SELL,
        catalog: trader::catalog::COMMON_MATERIALS,
        count: 10,
    });
    let t = s.trader_mut(service::TRADE_SELL).expect("trader page");
    assert_eq!(t.state, trader::TraderState::Idle, "the Sell create resets");
    assert!(t.request_quote(9).is_some());
    assert_eq!(
        s.apply(ServiceUpdate::Error {
            service: service::TRADE_SELL,
            error: 3,
        }),
        Some(VendorEvent::TraderFailed {
            service: service::TRADE_SELL,
            failure: trader::TraderFailure {
                text: error_text(service::TRADE_SELL, 3),
                child: trader::SELL_ERROR_CHILD,
                cancel: Some(TransactCommand::Cancel {
                    service: service::TRADE_SELL
                }),
            },
        })
    );
    assert_eq!(
        s.apply(ServiceUpdate::Error {
            service: service::TRADE_SELL,
            error: 3,
        }),
        None,
        "idle: ignored"
    );
}

/// A merchant sends its stock (`202`), then `195` for the Sell page: two pages,
/// so the window shows its tabs. **Fails if** the `195` is dropped.
#[test]
fn a_merchant_that_also_buys_has_two_pages() {
    let mut s = VendorSession::default();
    s.apply(ServiceUpdate::Begin { agent: 9 });
    s.apply(ServiceUpdate::Items(vec![101]));
    s.apply(ServiceUpdate::Inventory {
        service: service::BUY,
        factor: 1.0,
    });
    assert_eq!(
        s.apply(ServiceUpdate::Basic {
            service: service::SELL,
            value: 0
        }),
        Some(VendorEvent::Page {
            index: 1,
            new: false
        })
    );
    let services: Vec<u8> = s.pages().iter().map(|p| p.service).collect();
    assert_eq!(services, [service::BUY, service::SELL]);
    assert_eq!(s.pages()[0].items, [101], "the stock stays the Buy page's");
}

/// `195` for service 4 opens the Customize page at its flat price
/// (on create); Customize gives the
/// price and the item and waits for
/// `204`. A `195` of another service opens nothing.
#[test]
fn customize_takes_the_flat_price() {
    let mut s = VendorSession::default();
    s.apply(ServiceUpdate::Begin { agent: 7 });
    assert_eq!(
        s.apply(ServiceUpdate::Basic {
            service: 16,
            value: 1
        }),
        None
    );
    assert_eq!(
        s.apply(ServiceUpdate::Basic {
            service: service::CUSTOMIZE,
            value: 250
        }),
        Some(VendorEvent::Page {
            index: 0,
            new: true
        })
    );
    assert_eq!(
        s.customize(0, 42),
        Some(TransactCommand::Customize {
            item: 42,
            gold: 250
        })
    );
    assert!(matches!(
        s.apply(ServiceUpdate::Success {
            service: service::CUSTOMIZE
        }),
        Some(VendorEvent::Succeeded { .. })
    ));
    assert!(customize::can_customize(customize::FLAG_CUSTOMIZABLE, 1));
    assert!(!customize::can_customize(customize::FLAG_CUSTOMIZABLE, 2));
    assert!(!customize::can_customize(0, 1));
}

/// `197` for service 2 opens the collector page: the gathered list's first
/// id is the trophy, the rest the rewards;
/// Exchange gives the stacks and asks for one listed
/// reward, waits, and the success plays the page's sound. An empty list
/// opens nothing (the client asserts).
#[test]
fn a_collect_page_splits_the_trophy_from_the_rewards() {
    let mut s = VendorSession::default();
    s.apply(ServiceUpdate::Begin { agent: 7 });
    let collect = || ServiceUpdate::Collect {
        service: service::COLLECT,
        text: None,
    };
    assert_eq!(s.apply(collect()), None, "no list");
    s.apply(ServiceUpdate::Items(vec![900, 31, 32]));
    assert_eq!(
        s.apply(collect()),
        Some(VendorEvent::Page {
            index: 0,
            new: true
        })
    );
    let page = &s.pages()[0];
    assert_eq!(page.items, [31, 32]);
    assert_eq!(page.collect, Some((900, None)));
    assert_eq!(s.collect(0, 99, &[], &[]), None, "not a reward");
    let Some(TransactCommand::Collect {
        reward,
        stacks,
        quantities,
        count,
        whole,
    }) = s.collect(0, 32, &[(5, 2), (6, 1)], &[(5, 4), (6, 1)])
    else {
        panic!("an order");
    };
    assert_eq!((reward, count, whole), (32, 2, false));
    assert_eq!(
        (stacks[..2].to_vec(), quantities[..2].to_vec()),
        (vec![5, 6], vec![2, 1])
    );
    assert_eq!(
        s.apply(ServiceUpdate::Success {
            service: service::COLLECT
        }),
        Some(VendorEvent::Succeeded {
            service: service::COLLECT,
            sound: Some(collect::SOUND_SUCCESS)
        })
    );
}
