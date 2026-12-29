//! GWToolbox's bulk trader transaction (`eden_client::qol::bulk_transact`):
//! Ctrl on a trader page's "Request Quote" opens the "Transaction quantity"
//! prompt (`eden_ui::game::transact_quantity`) instead of asking; "Continue"
//! runs the quote / buy-or-sell loop, its prompt "Buying items..." until it
//! ends.

use std::time::Instant;

use eden_client::eden_text::{EdenText, resolve, template};
use eden_client::inventory::ItemOrder;
use eden_client::qol::bulk_transact::{self, BulkTransact, Line, Step};
use eden_client::ui_strings::{StringKey, StringService};
use eden_client::vendor::{TransactCommand, service};
use eden_ui::game::transact_quantity::{TransactNotify, TransactPrompt};
use eden_ui::game::vendor::PageKind;
use eden_ui::game::{Notify, Tree};

use super::VendorHost;
use eden_feeds::inventory_feed::InventoryHost;

/// The bulk transaction's state.
#[derive(Debug, Default)]
pub(super) struct BulkHost {
    /// Ctrl held this frame (the alert keys), and the Materials window's
    /// queue running (`MaterialsWindow::GetIsInProgress`).
    ctrl: bool,
    materials_busy: bool,
    /// A Ctrl+quote's `(item, selling)`, opened next frame.
    asked: Option<(u32, bool)>,
    /// The prompt and what it is for.
    prompt: Option<(TransactPrompt, u32, bool)>,
    /// The running transaction.
    run: Option<BulkTransact>,
    epoch: Option<Instant>,
    /// GWToolbox's log lines since the world last took them.
    lines: Vec<Line>,
    /// The Buy and Sell pages' quote help with the tip, once composed.
    help: Option<[Option<StringKey>; 2]>,
    /// The lines written (tests).
    #[cfg(test)]
    pub(in crate::world_ui) printed: Vec<String>,
}

impl BulkHost {
    fn now(&mut self) -> u32 {
        let epoch = *self.epoch.get_or_insert_with(Instant::now);
        u32::try_from(epoch.elapsed().as_millis()).unwrap_or(u32::MAX)
    }

    /// `pending_transaction.in_progress()` or its prompt open.
    const fn busy(&self) -> bool {
        self.run.is_some() || self.prompt.is_some() || self.asked.is_some()
    }
}

/// The trader service of a page's transaction.
const fn trader_service(selling: bool) -> u8 {
    if selling {
        service::TRADE_SELL
    } else {
        service::TRADE_BUY
    }
}

impl VendorHost {
    /// This frame's Ctrl and the Materials window's queue.
    pub const fn set_bulk_inputs(&mut self, ctrl: bool, materials_busy: bool) {
        self.bulk.ctrl = ctrl;
        self.bulk.materials_busy = materials_busy;
    }

    /// GWToolbox's lines since the last take.
    pub fn take_bulk_lines(&mut self) -> Vec<Line> {
        std::mem::take(&mut self.bulk.lines)
    }

    /// The Request Quote with Ctrl held (`kSendMerchantRequestQuote`'s
    /// hook): the prompt instead, unless a transaction runs or the
    /// Materials window's queue does. `true` when it took the click.
    pub(super) fn ask_bulk(&mut self, kind: PageKind, item: u32) -> bool {
        let b = &mut self.bulk;
        if !b.ctrl || b.busy() || b.materials_busy || !kind.is_trader() {
            return false;
        }
        b.asked = Some((item, kind == PageKind::TradeSell));
        true
    }

    /// `kVendorQuote` (`247`).
    pub(super) fn bulk_quote(&mut self, item: u32, price: u32) {
        let now = self.bulk.now();
        if let Some(run) = self.bulk.run.as_mut() {
            if item != run.item {
                tracing::warn!(item, expected = run.item, "bulk transaction: another quote");
            }
            run.on_quote(item, price, now);
        }
    }

    /// `kVendorTransComplete` (`204` on a trader page).
    pub(super) fn bulk_complete(&mut self) {
        let now = self.bulk.now();
        if let Some(run) = self.bulk.run.as_mut() {
            run.on_complete(now);
        }
    }

    /// `GAME_SMSG_TRANSACTION_REJECT` (a trader's service error).
    pub(super) fn bulk_reject(&mut self) {
        if let Some(run) = self.bulk.run.as_mut() {
            let line = run.on_reject();
            self.bulk.lines.push(line);
        }
    }

    /// The prompt's notifies; `true` when it took `n`.
    pub(super) fn bulk_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some((prompt, item, selling)) = self.bulk.prompt.as_ref() else {
            return false;
        };
        let (item, selling) = (*item, *selling);
        match prompt.notify(tree, n) {
            TransactNotify::Pass(_) => return false,
            TransactNotify::Consumed => {}
            TransactNotify::Continue(amount) => {
                let now = self.bulk.now();
                self.bulk.run = Some(BulkTransact::start(item, selling, amount, now));
                self.close_bulk_prompt(tree);
                let running = TransactPrompt::open_running(tree, selling);
                self.bulk.prompt = Some((running, item, selling));
            }
            TransactNotify::Cancel => {
                // `pending_cancel_transaction`: a running loop stops at its
                // next check; the prompt closes now.
                if let Some(run) = self.bulk.run.as_mut() {
                    run.cancel();
                }
                self.close_bulk_prompt(tree);
            }
        }
        true
    }

    /// `UpdateQuoteHelpText`: the trader pages' quote help with GWToolbox's
    /// tip after it, composed once per window (its handles released with
    /// the window's).
    #[allow(clippy::similar_names, reason = "the buy and sell keys")]
    pub(super) fn bulk_help(&mut self, tree: &mut Tree, service: &mut StringService) {
        use eden_ui::game::vendor::text::{TRADE_BUY_QUOTE_HELP, TRADE_SELL_QUOTE_HELP};
        let Some(w) = self.window.as_ref() else {
            return;
        };
        if self.bulk.help.is_none() {
            let tail = resolve(EdenText::TransactQuoteHelp, None, service.language());
            let mut key = |help| {
                let wire = bulk_transact::quote_help(help, &tail)?;
                let handle = service.submit_wire(wire);
                self.handles.push(handle);
                Some(StringKey::Wire(handle))
            };
            let buy = key(TRADE_BUY_QUOTE_HELP);
            let sell = key(TRADE_SELL_QUOTE_HELP);
            self.bulk.help = Some([buy, sell]);
        }
        let help = self.bulk.help;
        w.set_quote_help(tree, |kind| match kind {
            PageKind::TradeBuy => help.and_then(|h| h[0]),
            PageKind::TradeSell => help.and_then(|h| h[1]),
            _ => None,
        });
    }

    /// The `transact_quantity` shot pages (**invented** item): the prompt
    /// to buy at 1, or `running` the "Selling items..." form.
    pub fn open_bulk_shot(&mut self, tree: &mut Tree, running: bool) {
        self.close_bulk_prompt(tree);
        let prompt = if running {
            TransactPrompt::open_running(tree, true)
        } else {
            TransactPrompt::open(tree, false, 1)
        };
        self.bulk.prompt = Some((prompt, 0, running));
    }

    /// Closes a shot page's prompt.
    pub fn close_bulk_shot(&mut self, tree: &mut Tree) {
        self.close_bulk_prompt(tree);
    }

    /// The window's strings go back: compose the help again next time.
    pub(super) const fn bulk_release(&mut self) {
        self.bulk.help = None;
    }

    fn close_bulk_prompt(&mut self, tree: &mut Tree) {
        if let Some((p, _, _)) = self.bulk.prompt.take() {
            p.close(tree);
        }
    }

    /// Each frame: a Ctrl+quote's prompt opens; the loop steps
    /// (`ContinueTransaction`); its end closes the prompt.
    pub(super) fn bulk_frame(&mut self, tree: &mut Tree, inventory: &InventoryHost) {
        if let Some((item, selling)) = self.bulk.asked.take() {
            self.close_bulk_prompt(tree);
            let first = bulk_transact::first_amount(selling, inventory.item(item));
            let prompt = TransactPrompt::open(tree, selling, first);
            self.bulk.prompt = Some((prompt, item, selling));
        }
        let now = self.bulk.now();
        let Some(run) = self.bulk.run.as_mut() else {
            return;
        };
        let service = trader_service(run.selling);
        // `IsMapReady`: Eden's, the trader's page still open.
        let ready = self.session.trader_mut(service).is_some();
        let item = run.item;
        match run.step(now, ready) {
            Step::Wait => {}
            Step::Quote => {
                tracing::info!(item, "bulk transaction: quote (CtoS 76) sent");
                let c = TransactCommand::Quote { service, item };
                self.orders.push(ItemOrder::Transact(c.order()));
            }
            Step::Transact(price) => {
                tracing::info!(item, price, "bulk transaction: at the quote (CtoS 74)");
                let c = TransactCommand::Quoted {
                    service,
                    item,
                    price,
                };
                self.orders.push(ItemOrder::Transact(c.order()));
            }
            Step::Done(line) => {
                self.bulk.run = None;
                self.bulk.lines.extend(line);
                // The progress prompt closes once it is over.
                if self
                    .bulk
                    .prompt
                    .as_ref()
                    .is_some_and(|(p, _, _)| p.running())
                {
                    self.close_bulk_prompt(tree);
                }
            }
        }
    }
}

impl crate::world_ui::WorldUi {
    /// The `transact_quantity` shot pages: `Some(running)` opens, `None`
    /// closes.
    pub(in crate::world_ui) fn bulk_shot(&mut self, tree: &mut Tree, open: Option<bool>) {
        match open {
            Some(running) => self.hud.vendor.open_bulk_shot(tree, running),
            None => self.hud.vendor.close_bulk_shot(tree),
        }
    }

    /// A GWToolbox log line as a local chat line: `Log::Flash` in the
    /// global channel, `ErrorW` / `WarningW` in the warning colour (the
    /// system sender, as the other `QoL` lines), in the shown language.
    pub(in crate::world_ui) fn bulk_line(&mut self, line: Line) {
        use eden_client::chat::CommType;
        let (channel, text) = match line {
            Line::Flash(t) => (CommType::Global, t),
            Line::Error(t) | Line::Warning(t) => (CommType::Warning, t),
        };
        let text = template(text, self.chat_language());
        #[cfg(test)]
        self.hud.vendor.bulk.printed.push(text.to_owned());
        self.chat.system_text(channel.wire(), text);
    }
}

#[cfg(test)]
impl VendorHost {
    /// The open prompt (tests).
    pub fn bulk_prompt(&self) -> Option<&TransactPrompt> {
        self.bulk.prompt.as_ref().map(|(p, _, _)| p)
    }

    /// The transactions left (tests).
    pub fn bulk_left(&self) -> Option<u32> {
        self.bulk.run.as_ref().map(BulkTransact::left)
    }
}

#[cfg(test)]
mod tests {
    use eden_client::inventory::ItemOrder;
    use eden_client::vendor::{ServiceUpdate, TransactCommand, service, trader};
    use eden_ui::game::vendor::PageKind;
    use eden_ui::game::widgets::edit_box::EditBox;
    use eden_ui::game::{Notify, Tree};

    use super::super::VendorHost;
    use eden_client::eden_text::EdenText;
    use eden_client::qol::bulk_transact::Line;
    use eden_feeds::inventory_feed::InventoryHost;

    const ITEM: u32 = 501;

    fn quote() -> ItemOrder {
        ItemOrder::Transact(
            TransactCommand::Quote {
                service: service::TRADE_BUY,
                item: ITEM,
            }
            .order(),
        )
    }

    /// Ctrl on a trader's Request Quote opens the quantity prompt (at 1 to
    /// buy) instead of asking; "+" makes it 2; "Continue" runs quote → buy
    /// at the quote → success twice, then "Transaction complete" and the
    /// prompt closes. Without Ctrl, with the Materials queue running, or on
    /// a merchant page, it is the plain quote. Catches the quote asked with
    /// Ctrl, a buy without its quote, or the loop not ending.
    #[test]
    #[allow(clippy::assert_is_empty, reason = "test fixtures")]
    fn ctrl_on_request_quote_buys_the_quantity_one_quote_at_a_time() {
        let mut tree = crate::world_ui::test_support::plain_1280x800();
        let inventory = InventoryHost::default();
        let mut host = VendorHost::default();
        host.seed_shot_trader(vec![ITEM], trader::catalog::RUNES);
        let _ = host.take_orders();
        assert!(!host.ask_bulk(PageKind::TradeBuy, ITEM), "no Ctrl");
        host.set_bulk_inputs(true, true);
        assert!(
            !host.ask_bulk(PageKind::TradeBuy, ITEM),
            "materials running"
        );
        host.set_bulk_inputs(true, false);
        assert!(!host.ask_bulk(PageKind::Buy, ITEM), "a merchant page");
        assert!(host.ask_bulk(PageKind::TradeBuy, ITEM));
        host.bulk_frame(&mut tree, &inventory);
        let prompt = host.bulk_prompt().expect("the prompt");
        assert!(!prompt.running());
        let (qty, steps, go, _) = prompt.parts();
        let (qty, [_, plus], go) = (qty.expect("box"), steps.expect("steps"), go.expect("go"));
        let number = |tree: &mut Tree| tree.control_mut::<EditBox>(qty).and_then(|e| e.number());
        assert_eq!(number(&mut tree), Some(1), "1 to buy");
        assert!(host.bulk_notify(&mut tree, Notify::Activated(plus)));
        assert_eq!(number(&mut tree), Some(2));
        assert!(host.bulk_notify(&mut tree, Notify::Activated(go)));
        assert!(
            host.bulk_prompt()
                .is_some_and(eden_ui::game::transact_quantity::TransactPrompt::running),
            "Buying items..."
        );
        assert_eq!(host.bulk_left(), Some(2));
        for _ in 0..2 {
            host.bulk_frame(&mut tree, &inventory);
            assert_eq!(host.take_orders(), vec![quote()], "the quote first");
            host.bulk_frame(&mut tree, &inventory);
            assert!(host.take_orders().is_empty(), "waits for it");
            host.apply(ServiceUpdate::Quote {
                item: ITEM,
                price: 120,
            });
            host.bulk_frame(&mut tree, &inventory);
            let buy = TransactCommand::Quoted {
                service: service::TRADE_BUY,
                item: ITEM,
                price: 120,
            };
            assert_eq!(host.take_orders(), vec![ItemOrder::Transact(buy.order())]);
            host.bulk_complete();
        }
        host.bulk_frame(&mut tree, &inventory);
        assert!(host.take_orders().is_empty());
        assert_eq!(host.bulk_left(), None, "over");
        assert!(host.bulk_prompt().is_none(), "closed");
        assert_eq!(
            host.take_bulk_lines(),
            vec![Line::Flash(EdenText::TransactComplete)]
        );
    }

    /// The running prompt's Cancel stops the loop before its next send;
    /// the prompt's Cancel closes it with nothing sent. Catches a buy sent
    /// after Cancel.
    #[test]
    fn cancel_stops_the_bulk_transaction() {
        let mut tree = crate::world_ui::test_support::plain_1280x800();
        let inventory = InventoryHost::default();
        let mut host = VendorHost::default();
        host.seed_shot_trader(vec![ITEM], trader::catalog::RUNES);
        let _ = host.take_orders();
        host.set_bulk_inputs(true, false);
        assert!(host.ask_bulk(PageKind::TradeBuy, ITEM));
        host.bulk_frame(&mut tree, &inventory);
        let (_, _, _, cancel) = host.bulk_prompt().expect("prompt").parts();
        assert!(host.bulk_notify(&mut tree, Notify::Activated(cancel)));
        assert!(host.bulk_prompt().is_none() && host.bulk_left().is_none());
        assert!(host.ask_bulk(PageKind::TradeBuy, ITEM));
        host.bulk_frame(&mut tree, &inventory);
        let (_, _, go, _) = host.bulk_prompt().expect("prompt").parts();
        assert!(host.bulk_notify(&mut tree, Notify::Activated(go.expect("go"))));
        host.bulk_frame(&mut tree, &inventory);
        assert_eq!(host.take_orders(), vec![quote()]);
        host.apply(ServiceUpdate::Quote {
            item: ITEM,
            price: 120,
        });
        let (_, _, _, cancel) = host.bulk_prompt().expect("running").parts();
        assert!(host.bulk_notify(&mut tree, Notify::Activated(cancel)));
        host.bulk_frame(&mut tree, &inventory);
        assert!(host.take_orders().is_empty(), "no buy after Cancel");
        assert_eq!(host.bulk_left(), None);
    }
}
