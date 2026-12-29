//! The item drop's tests.

use super::*;

const EXPLORABLE: DropGate = DropGate {
    explorable: true,
    cinematic: false,
};

fn item(count: u16) -> DropSource {
    DropSource::Item {
        item: 9,
        flags: 0,
        count,
    }
}

#[test]
fn an_outpost_offers_no_drop_and_sends_nothing() {
    let outpost = DropGate::default();
    assert_eq!(
        decide(item(1), outpost, false, TradeClock::default(), 0),
        DropDecision::Refused
    );
    assert!(!may_send(
        DropDecision::Drop {
            item: 9,
            quantity: 1
        },
        outpost
    ));
}

#[test]
fn stacks_skip_the_trade_confirm_and_singles_ask() {
    let t = TradeClock::default();
    assert_eq!(
        decide(item(10), EXPLORABLE, true, t, 0),
        DropDecision::AskQuantity { item: 9, max: 10 }
    );
    assert_eq!(
        decide(item(1), EXPLORABLE, true, t, 0),
        DropDecision::Confirm {
            item: 9,
            text: text::CONFIRM_TRADING
        }
    );
}

#[test]
fn the_60_s_window_is_half_open_and_starts_expired() {
    let mut t = TradeClock::default();
    assert_eq!(
        decide(item(1), EXPLORABLE, false, t, 0),
        DropDecision::Drop {
            item: 9,
            quantity: 1
        }
    );
    t.closed(1000);
    assert!(matches!(
        decide(item(1), EXPLORABLE, false, t, 60_999),
        DropDecision::Confirm { text, .. } if text == text::CONFIRM_TRADED
    ));
    assert_eq!(
        decide(item(1), EXPLORABLE, false, t, 61_000),
        DropDecision::Drop {
            item: 9,
            quantity: 1
        }
    );
}

#[test]
fn undroppable_items_and_bags() {
    let undroppable = DropSource::Item {
        item: 1,
        flags: FLAG_UNDROPPABLE,
        count: 1,
    };
    assert!(!accepts(undroppable, EXPLORABLE));
    assert!(!accepts(
        DropSource::Bag {
            item: 2,
            contents: 1
        },
        EXPLORABLE
    ));
    assert!(accepts(
        DropSource::Bag {
            item: 2,
            contents: 0
        },
        EXPLORABLE
    ));
}

#[test]
fn the_quantity_rejects_past_max() {
    let mut q = QuantityPrompt::new(9, 7);
    q.typed(12);
    assert_eq!(q.value, 1);
    q.typed(0);
    assert!(!q.ok_enabled());
    q.maximum();
    assert_eq!(q.value, 7);
}

/// The split prompt: a changed count moves `max` and clamps
/// the value down; the same count changes nothing.
#[test]
fn the_quantity_follows_the_stack() {
    let mut q = QuantityPrompt::new(9, 7);
    q.maximum();
    assert!(!q.set_count(7));
    assert!(q.set_count(4));
    assert_eq!((q.max, q.value), (4, 4));
    assert!(q.set_count(10));
    assert_eq!((q.max, q.value), (10, 4), "a larger stack keeps the value");
}

/// An item detail ends a running reservation; an item without one reports none.
#[test]
fn a_detail_destroys_the_items_reservation() {
    let mut r = Reservations::default();
    r.assign(4, 9, 10.0, 0);
    assert_eq!(r.owner(4, 1), Some(9));
    assert!(r.destroy(4));
    assert_eq!(r.owner(4, 1), None);
    assert!(!r.destroy(4));
    assert!(r.is_empty());
}

#[test]
fn the_gold_shortcut_and_its_byte() {
    let gold = |g| {
        decide(
            DropSource::Gold { gold: g },
            EXPLORABLE,
            false,
            TradeClock::default(),
            0,
        )
    };
    assert_eq!(gold(1), DropDecision::DropGold { amount: 1 });
    assert_eq!(gold(2), DropDecision::AskGold { max: 2 });
    assert!(!may_send(
        DropDecision::Drop {
            item: 1,
            quantity: 251
        },
        EXPLORABLE
    ));
}
