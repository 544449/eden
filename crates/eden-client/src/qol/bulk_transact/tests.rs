use super::*;

const ITEM: u32 = 42;

/// Two buys run quote → buy at the quote → success, twice, then
/// "Transaction complete". Catches a buy sent without its quote, a success not
/// counted, or the loop not ending.
#[test]
fn a_bulk_buy_quotes_and_buys_each_unit_then_completes() {
    let mut t = BulkTransact::start(ITEM, false, 2, 0);
    for done in 0..2 {
        assert_eq!(t.step(10, true), Step::Quote, "quote {done}");
        assert_eq!(t.step(20, true), Step::Wait, "waits for the quote");
        t.on_quote(ITEM, 150, 30);
        assert_eq!(t.step(40, true), Step::Transact(150));
        assert_eq!(t.step(50, true), Step::Wait, "waits for the trade");
        t.on_complete(60);
    }
    assert_eq!(t.left(), 0);
    assert_eq!(
        t.step(70, true),
        Step::Done(Some(Line::Flash(EdenText::TransactComplete)))
    );
}

/// A quote not answered is asked once more, then the loop ends with
/// GWToolbox's error; a trade not answered likewise. Catches a wait forever or
/// a give-up on the first timeout.
#[test]
fn an_unanswered_step_is_asked_again_once_then_gives_up() {
    let mut t = BulkTransact::start(ITEM, true, 5, 0);
    assert_eq!(t.step(0, true), Step::Quote);
    assert_eq!(t.step(TIMEOUT_MS + 1, true), Step::Wait, "retry");
    assert_eq!(t.step(TIMEOUT_MS + 2, true), Step::Quote, "asked again");
    assert_eq!(
        t.step(2 * TIMEOUT_MS + 3, true),
        Step::Done(Some(Line::Error(EdenText::TransactQuoteTimeout)))
    );
    let mut t = BulkTransact::start(ITEM, true, 5, 0);
    let _ = t.step(0, true);
    t.on_quote(ITEM, 9, 0);
    assert_eq!(t.step(0, true), Step::Transact(9));
    assert_eq!(t.step(TIMEOUT_MS + 1, true), Step::Wait);
    assert_eq!(t.step(TIMEOUT_MS + 1, true), Step::Quote);
    t.on_quote(ITEM, 9, TIMEOUT_MS + 1);
    assert_eq!(
        t.step(TIMEOUT_MS + 1, true),
        Step::Transact(9),
        "retries reset"
    );
    assert_eq!(t.step(2 * TIMEOUT_MS + 2, true), Step::Wait);
}

/// Cancel, a trader rejection or the map going away stop it at the next
/// pending or quoted step without a line; a quote for another item ends it
/// with the error. Catches a buy sent after a cancel.
#[test]
fn a_cancel_or_a_rejection_stops_before_the_next_send() {
    let mut t = BulkTransact::start(ITEM, false, 3, 0);
    let _ = t.step(0, true);
    t.on_quote(ITEM, 5, 0);
    t.cancel();
    assert_eq!(t.step(0, true), Step::Done(None), "quoted, cancelled");
    let mut t = BulkTransact::start(ITEM, false, 3, 0);
    assert_eq!(t.on_reject(), Line::Warning(EdenText::TransactRejected));
    assert_eq!(t.step(0, true), Step::Done(None), "rejected");
    let mut t = BulkTransact::start(ITEM, false, 3, 0);
    assert_eq!(t.step(0, false), Step::Done(None), "map not ready");
    let mut t = BulkTransact::start(ITEM, false, 3, 0);
    let _ = t.step(0, true);
    t.on_quote(ITEM + 1, 5, 0);
    assert!(matches!(
        t.step(0, true),
        Step::Done(Some(Line::Error(EdenText::TransactQuoteOther)))
    ));
}

/// The quote help composes: the client's string, then the tip as a
/// literal. Catches a refused literal (no help shown).
#[test]
fn the_quote_help_appends_the_tip() {
    let wire = quote_help(0x41c, "Hold Ctrl").expect("composed");
    let units = wire.units();
    assert!(units.contains(&eden_text::CONCAT_CODED));
    assert_eq!(units.last(), Some(&eden_text::TERM_FINAL));
}

/// The prompt's first quantity: 1 to buy; a sell's stack, a tenth for a
/// common material; edits below 1 are 1. Catches a buy of the stack or a common
/// material sold by unit.
#[test]
fn the_first_quantity_is_one_to_buy_and_the_stack_to_sell() {
    let mut item = Item {
        data: crate::inventory::ItemData::default(),
        quantity: 250,
        formula: 0,
        salvageable: 0,
        high: None,
        at: None,
        profession: crate::inventory::NO_PROFESSION,
        customized: false,
    };
    assert_eq!(first_amount(false, Some(&item)), 1);
    assert_eq!(first_amount(true, Some(&item)), 250);
    item.data.item_type = item_type::MATERIALS_ZCOINS;
    assert_eq!(first_amount(true, Some(&item)), 25, "a common material");
    assert_eq!(first_amount(true, None), 1);
    assert_eq!(edited_amount(0), 1);
    assert_eq!(edited_amount(7), 7);
}
