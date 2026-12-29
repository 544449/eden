use super::{BUNDLES, Bundle, Failure, Price, QuoteQueue, QuoteStep, SLOTS, conset_text, slot};
use crate::ui_strings::Language;

const EN: Language = Language::ENGLISH;

fn price_text(prices: &[Price; SLOTS], bundle: &Bundle) -> String {
    super::price_text(prices, bundle, EN)
}

/// The essence's price text through its states: unknown, queued, sent, the
/// quoted total (5 feathers + 5 dust per unit of 10, + 250 gold).
#[test]
fn a_bundles_price_text_follows_its_materials() {
    let mut prices = [Price::Unknown; SLOTS];
    let essence = &BUNDLES[0];
    assert_eq!(price_text(&prices, essence), "Price: -");
    prices[usize::from(slot::FEATHER)] = Price::Queued;
    prices[usize::from(slot::DUST)] = Price::Queued;
    assert_eq!(price_text(&prices, essence), "Price: Computing (in queue)");
    prices[usize::from(slot::FEATHER)] = Price::Sent;
    assert_eq!(
        price_text(&prices, essence),
        "Price: Computing (request sent)"
    );
    prices[usize::from(slot::FEATHER)] = Price::Gold(100);
    prices[usize::from(slot::DUST)] = Price::Gold(200);
    assert_eq!(price_text(&prices, essence), "Price: 1.75 k");
    prices[usize::from(slot::DUST)] = Price::NotAvailable;
    assert_eq!(
        price_text(&prices, essence),
        "Price: (Material not available)"
    );
    assert_eq!(
        conset_text(&prices, EN),
        "Full Conset Price: (Material not available)"
    );
    prices[usize::from(slot::DUST)] = Price::Gold(200);
    prices[usize::from(slot::IRON_INGOT)] = Price::Gold(100);
    prices[usize::from(slot::BONE)] = Price::Gold(100);
    assert_eq!(conset_text(&prices, EN), "Full Conset Price: 4.75 k");
    let german = Language(3);
    assert_eq!(super::price_text(&prices, essence, german), "Preis: 1,75 k");
}

/// One quote at a time: a request per queued material once the trader is
/// open, its quote prices it, the next waits 100 ms; a quote for another
/// item, a material the trader lacks, or 3 s without a quote cancel.
/// Fails when the in-flight check is dropped (two requests at once).
#[test]
fn the_quote_queue_asks_one_at_a_time() {
    let mut q = QuoteQueue::default();
    q.enqueue(slot::FEATHER);
    q.enqueue(slot::DUST);
    let item_of = |s: u8| Some(1000 + u32::from(s));
    assert_eq!(q.step(0, false, item_of), QuoteStep::Idle, "no trader");
    assert_eq!(q.step(0, true, item_of), QuoteStep::Request(1011));
    assert_eq!(q.step(10, true, item_of), QuoteStep::Idle, "in flight");
    assert!(q.on_quote(20, 1011, 150));
    assert_eq!(q.prices()[usize::from(slot::FEATHER)], Price::Gold(150));
    assert_eq!(q.step(50, true, item_of), QuoteStep::Idle, "the 100 ms gap");
    assert_eq!(q.step(200, true, item_of), QuoteStep::Request(1009));
    assert_eq!(
        q.step(4000, true, item_of),
        QuoteStep::Cancelled(Failure::QuoteTimeout)
    );
    assert_eq!(q.prices()[usize::from(slot::DUST)], Price::Unknown);
    assert_eq!(q.pending(), 0);
    q.enqueue(slot::BONE);
    assert_eq!(
        q.step(5000, true, |_| None),
        QuoteStep::Cancelled(Failure::NoItem)
    );
    assert_eq!(q.prices()[usize::from(slot::BONE)], Price::NotAvailable);
    q.enqueue(slot::BONE);
    assert_eq!(q.step(6000, true, item_of), QuoteStep::Request(1000));
    assert!(!q.on_quote(6010, 77, 1), "another item's quote");
    assert_eq!(q.pending(), 0);
}

/// A bundle's "Buy" units (`5 * qty`, `10 * qty`,
/// `ceil(2.5 * qty)`), less the stock's units with `use_stock`.
/// Fails when the stock is ignored with `use_stock`.
#[test]
fn a_bundle_buy_queues_its_units_less_the_stock() {
    use super::{BUNDLES, bundle_purchases};
    let essence = &BUNDLES[0];
    assert_eq!(bundle_purchases(essence, 1, [0, 0], false).len(), 10);
    let with_stock = bundle_purchases(essence, 1, [30, 0], true);
    assert_eq!(
        with_stock
            .iter()
            .map(|&m| usize::from(m == slot::FEATHER))
            .sum::<usize>(),
        2
    );
    assert_eq!(
        with_stock
            .iter()
            .map(|&m| usize::from(m == slot::DUST))
            .sum::<usize>(),
        5
    );
    assert_eq!(
        bundle_purchases(essence, 1, [30, 0], false).len(),
        10,
        "stock off"
    );
    assert_eq!(
        bundle_purchases(&BUNDLES[4], 1, [0, 0], false).len(),
        6,
        "ceil(2.5)"
    );
    assert_eq!(bundle_purchases(&BUNDLES[3], 2, [999, 999], true).len(), 0);
}

/// A buy is quoted, checks the gold (a withdraw
/// with `manage_gold`, else cancelled), buys at the quote, and ends when the
/// trade completed and the bag count changed. Fails when the count check is
/// dropped.
#[test]
fn a_buy_quotes_checks_gold_buys_and_waits_for_the_count() {
    use super::{QuoteStep, Wallet};
    let mut q = QuoteQueue::default();
    let item_of = |_| Some(500);
    let rich = Wallet {
        character: 1000,
        storage: 0,
        manage_gold: false,
    };
    q.enqueue_buy(slot::DUST);
    assert_eq!(q.progress(), (0, 1));
    assert_eq!(
        q.advance(0, true, item_of, rich, |_| 0),
        QuoteStep::Request(500)
    );
    assert!(q.on_quote(10, 500, 200));
    assert_eq!(
        q.advance(20, true, item_of, rich, |_| 0),
        QuoteStep::Idle,
        "to ManagingGold"
    );
    assert_eq!(
        q.advance(30, true, item_of, rich, |_| 0),
        QuoteStep::Buy {
            item: 500,
            price: 200
        }
    );
    q.on_complete();
    assert_eq!(
        q.advance(40, true, item_of, rich, |_| 0),
        QuoteStep::Idle,
        "count unchanged"
    );
    assert_eq!(q.pending(), 1);
    assert_eq!(q.advance(50, true, item_of, rich, |_| 10), QuoteStep::Idle);
    assert_eq!(q.pending(), 0);
    assert_eq!(q.progress(), (1, 1));
    // Poor: cancelled without manage_gold, a withdraw with it.
    let poor = Wallet {
        character: 50,
        storage: 5000,
        manage_gold: false,
    };
    q.enqueue_buy(slot::DUST);
    assert_eq!(
        q.advance(1000, true, item_of, poor, |_| 0),
        QuoteStep::Request(500)
    );
    q.on_quote(1010, 500, 200);
    assert_eq!(
        q.advance(1020, true, item_of, poor, |_| 0),
        QuoteStep::Cancelled(Failure::NotEnoughGold)
    );
    let managed = Wallet {
        manage_gold: true,
        ..poor
    };
    q.enqueue_buy(slot::DUST);
    assert_eq!(
        q.advance(2000, true, item_of, managed, |_| 0),
        QuoteStep::Request(500)
    );
    q.on_quote(2010, 500, 200);
    assert_eq!(
        q.advance(2020, true, item_of, managed, |_| 0),
        QuoteStep::Withdraw
    );
    assert_eq!(
        q.advance(6000, true, item_of, managed, |_| 0),
        QuoteStep::Cancelled(Failure::GoldTimeout)
    );
}

/// A sell asks the Sell page's quote, deposits with
/// `manage_gold` when the character would pass 99 999 (else cancelled,
/// `TooMuchGold`), sells at the quote and ends on the count change. Fails when
/// the sell's limit check is dropped.
#[test]
fn a_sell_quotes_deposits_over_the_limit_and_sells() {
    use super::{Kind, QuoteStep, Wallet};
    let item_of = |_: u8, kind: Kind| Some(if kind == Kind::Sell { 700 } else { 500 });
    let mut q = QuoteQueue::default();
    let light = Wallet {
        character: 1000,
        storage: 0,
        manage_gold: false,
    };
    q.enqueue_sell(slot::DUST);
    assert_eq!(
        q.advance_with(0, true, item_of, light, |_| 20),
        QuoteStep::RequestSell(700)
    );
    assert!(q.on_quote(10, 700, 150));
    assert_eq!(
        q.advance_with(20, true, item_of, light, |_| 20),
        QuoteStep::Idle,
        "to ManagingGold"
    );
    assert_eq!(
        q.advance_with(30, true, item_of, light, |_| 20),
        QuoteStep::Sell {
            item: 700,
            price: 150
        }
    );
    q.on_complete();
    assert_eq!(
        q.advance_with(40, true, item_of, light, |_| 10),
        QuoteStep::Idle
    );
    assert_eq!(q.pending(), 0, "sold: the count changed");
    // Near the character's limit: cancelled without manage_gold.
    let full = Wallet {
        character: 99_950,
        storage: 10,
        manage_gold: false,
    };
    q.enqueue_sell(slot::DUST);
    assert_eq!(
        q.advance_with(1000, true, item_of, full, |_| 20),
        QuoteStep::RequestSell(700)
    );
    q.on_quote(1010, 700, 150);
    assert_eq!(
        q.advance_with(1020, true, item_of, full, |_| 20),
        QuoteStep::Cancelled(Failure::TooMuchGold)
    );
    let managed = Wallet {
        manage_gold: true,
        ..full
    };
    q.enqueue_sell(slot::DUST);
    assert_eq!(
        q.advance_with(2000, true, item_of, managed, |_| 20),
        QuoteStep::RequestSell(700)
    );
    q.on_quote(2010, 700, 150);
    assert_eq!(
        q.advance_with(2020, true, item_of, managed, |_| 20),
        QuoteStep::Deposit
    );
}

/// The status line: "Working [done / queued]" while
/// any is left, "Ready" after; a cancel counts what it dropped as done (each
/// `Dequeue`), and a failure leaves its warning once. Fails when `cancel` does
/// not count the dropped ("Working [0 / 2]").
#[test]
fn the_status_line_counts_a_cancel_as_done_and_keeps_the_warning() {
    let mut q = QuoteQueue::default();
    assert_eq!(q.status_text(EN), "Ready [0 / 0]");
    assert!(q.fraction().abs() < f32::EPSILON);
    q.enqueue(slot::FEATHER);
    q.enqueue(slot::DUST);
    assert_eq!(q.status_text(EN), "Working [0 / 2]");
    q.cancel();
    assert_eq!(q.status_text(EN), "Ready [2 / 2]");
    assert!((q.fraction() - 1.0).abs() < f32::EPSILON);
    assert_eq!(q.take_warning(), None, "the player's Cancel warns nothing");
    q.enqueue(slot::BONE);
    assert_eq!(
        q.status_text(EN),
        "Working [0 / 1]",
        "a new queue counts afresh"
    );
    assert_eq!(
        q.step(0, true, |_| None),
        QuoteStep::Cancelled(Failure::NoItem)
    );
    assert_eq!(q.take_warning(), Some(Failure::NoItem));
    assert_eq!(q.take_warning(), None);
    q.enqueue(slot::BONE);
    assert_eq!(q.step(1000, true, |_| Some(5)), QuoteStep::Request(5));
    assert!(!q.on_quote(1010, 6, 1));
    assert_eq!(q.take_warning(), Some(Failure::OtherItem));
}

/// The common / rare "Buy" counts: a common
/// material's stock counts in tens, a rare one's in ones; without
/// `use_stock` the quantity as typed (at least 1). Fails when the rare branch
/// is dropped.
#[test]
fn common_and_rare_buys_subtract_the_stock_in_their_units() {
    use super::units_to_buy;
    assert_eq!(
        units_to_buy(slot::DUST, 5, 30, true),
        2,
        "common: 30 = 3 units"
    );
    assert_eq!(
        units_to_buy(super::RARE[0], 5, 3, true),
        2,
        "rare: 3 = 3 units"
    );
    assert_eq!(units_to_buy(slot::DUST, 5, 30, false), 5);
    assert_eq!(units_to_buy(slot::DUST, 0, 0, false), 1, "at least 1");
    assert_eq!(units_to_buy(slot::DUST, 2, 999, true), 0);
}

/// Every failure has a chat line: the two gold ones the game's own strings,
/// the others Eden's literal in the language. Catches a refused body (no line
/// at all).
#[test]
fn every_failure_has_its_chat_line() {
    use Failure as F;
    for why in [
        F::TooMuchGold,
        F::NotEnoughGold,
        F::QuoteTimeout,
        F::GoldTimeout,
        F::TradeTimeout,
        F::NoItem,
        F::OtherItem,
    ] {
        let body = why.chat_body(Language(10));
        assert!(body.is_some_and(|b| !b.is_empty()), "{why:?}");
    }
    assert_ne!(
        F::NoItem.chat_body(EN),
        F::NoItem.chat_body(Language(10)),
        "in the language"
    );
    assert_ne!(F::TooMuchGold.chat_body(EN), F::NotEnoughGold.chat_body(EN));
}
