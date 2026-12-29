//! GWToolbox's Materials window
//! (`eden_client::qol::materials`): the five bundle rows (icon, name, price text,
//! "Price Check"; the full conset's price as the first three price texts'
//! tip), the status line ("Ready [done / queued]", the progress bar,
//! "Cancel") and the two settings' check boxes, which set the options'
//! switches. A failure cancels the queue with GWToolbox's warning as a
//! local chat line in the warning colour. A "Price Check" queues both of the
//! bundle's materials; the queue asks the open material trader's Buy page
//! one quote at a time (`CtoS 76`, `TransactCommand::Quote`) and takes the
//! answers (`247 TradeQuote`, the vendor host's [`VendorHost::take_quotes`]).
//! Each bundle row's "Buy" queues the
//! trader units of its two materials for one item (`bundle_purchases`, less
//! the stock with `EdenMaterialsUseStock`); each unit is quoted, the gold
//! checked (`EdenMaterialsManageGold`: a withdraw, `CtoS 124`), bought at the
//! quote (`CtoS 74`, `TransactCommand::Quoted`) and done once the trade
//! succeeded (`204`) and the bags' count changed. The quantity is the
//! row's box (GWToolbox's box defaults to 1).
//! Under the rows, GWToolbox's common
//! and rare lines (`Draw` 700-790): a material drop list, a quantity box (at
//! least 1), "Buy" (`units_to_buy`, the stock with `use_stock`) and "Sell"
//! (that many units); the names are the game's own. Each bundle
//! row's own quantity box (`bundle_purchases`' `qty`, at least 1) over a
//! "Quantity" cell before its "Buy" (**OURS**: the column's header).
//!
//! The window's drawing, its rows' layout, images and tip are
//! `eden_ui::game::materials`'s; this host owns the queue, the values kept
//! across a reopen and the clicks.
//!
//! Eden-original glue; the rules are `eden_client::qol::materials`'s.
//!
//! [`VendorHost::take_quotes`]: super::vendor::VendorHost::take_quotes

use std::time::Instant;

use eden_client::inventory::ItemOrder;
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::materials::{
    BUNDLES, Kind, QuoteQueue, QuoteStep, SLOTS, Wallet, bundle_purchases, conset_text, price_text,
    units_to_buy,
};
use eden_client::ui_strings::Language;
use eden_client::vendor::{TransactCommand, service};
use eden_ui::game::materials::{
    Labels, Layout, PickerLine, Samples, box_qty, line_slots, set_box, set_check, set_line,
    set_progress,
};
use eden_ui::game::{FrameId, Notify, Resources, Tree};

/// The status line's index after the bundles (its "Cancel").
const STATUS_ROW: usize = BUNDLES.len() + 1;
/// A bundle row's "Price Check" (and the status line's
/// "Cancel").
const CHECK_COLUMN: usize = 0;
/// A bundle row's "Buy".
const BUY_COLUMN: usize = 2;
/// `CountItemByMaterialSlot`'s default last bag (`Bag_2`, Eden slot 3).
const BAGS_LAST: u8 = 3;
/// The stock's last bag (`Storage_14`, Eden slot 20).
const STOCK_LAST: u8 = 20;

/// The boxes' and drop lists' values while the
/// game runs (GWToolbox's function statics `qty_essence` .. `qty_resscroll`,
/// `common_idx` / `common_qty`, `rare_idx` / `rare_qty`, `Draw` 510-748:
/// kept across a close and reopen, not in its settings file, so 1 / the
/// first material again at the next start).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Kept {
    /// Each bundle row's quantity.
    bundle: [u32; BUNDLES.len()],
    /// Each picker line's material (0 common, 1 rare).
    picked: [usize; 2],
    /// Each picker line's quantity.
    picker_qty: [u32; 2],
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            bundle: [1; BUNDLES.len()],
            picked: [0; 2],
            picker_qty: [1; 2],
        }
    }
}

/// What the shot page's pointer rests on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::world_ui) enum ShotHover {
    /// The first bundle's image (its name and materials).
    Image,
    /// The first bundle's price text (the conset's price).
    Price,
}

/// What the window's lines show (they change with
/// the quotes).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Texts {
    /// Each bundle's price text (`GetPrice`).
    prices: Vec<String>,
    /// The full conset's (`FullConsPriceTooltip`, the first rows' tip).
    conset: String,
    /// GWToolbox's "Ready [done / queued]".
    status: String,
    /// `(trans_done, trans_queued)`: the progress bar.
    progress: (usize, usize),
}

/// The window's frames.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Frames {
    window: FrameId,
    /// Each bundle row's price line.
    prices: Vec<FrameId>,
    status: FrameId,
    progress: FrameId,
    /// "Automatically manage gold", "Use stock".
    checks: [FrameId; 2],
}

/// The queue, the window and its clicks.
#[derive(Debug, Default)]
pub(crate) struct MaterialsHost {
    /// The controls' values across a reopen.
    kept: Kept,
    queue: QuoteQueue,
    /// The window and its lines.
    frames: Option<Frames>,
    /// What the lines show.
    texts: Option<Texts>,
    /// A row button clicked, `(row, column)`.
    click: Option<(usize, usize)>,
    closed: bool,
    epoch: Option<Instant>,
    /// The two picker lines, their open drop-list popups, and their
    /// notifies waiting for the frame (it has the tree).
    pickers: Option<[PickerLine; 2]>,
    popups: [Option<FrameId>; 2],
    pending: Vec<Notify>,
    /// Each bundle row's quantity box.
    bundle_qty: Vec<FrameId>,
    /// Each bundle row's item image.
    bundle_icons: Vec<FrameId>,
    /// The rows' buttons ("Price Check", "Buy", the
    /// status line's "Cancel") with `(row, column)`.
    buttons: Vec<(FrameId, usize, usize)>,
    /// The labels' widths, once measured.
    labels: Labels,
    /// The texts measured, in the shown language (English before the first).
    samples: Option<Samples>,
    /// The hovered image's tip frame.
    tip: Option<FrameId>,
    /// The settings as the check boxes show them (`manage_gold`,
    /// `use_stock`).
    checks: [bool; 2],
    /// The shot page's pointer stays on the first
    /// image or price text (again after a reopen).
    shot_hover: Option<ShotHover>,
    /// A test's clock, ms.
    #[cfg(test)]
    now_at: Option<u64>,
}

impl MaterialsHost {
    /// `GetIsInProgress`: the queue holds a transaction.
    pub(in crate::world_ui) fn in_progress(&self) -> bool {
        self.queue.pending() > 0
    }

    fn now_ms(&mut self) -> u64 {
        #[cfg(test)]
        if let Some(t) = self.now_at {
            return t;
        }
        let epoch = *self.epoch.get_or_insert_with(Instant::now);
        u64::try_from(epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// The language the window shows.
    fn language(&self) -> Language {
        self.samples
            .as_ref()
            .map_or(Language::ENGLISH, |s| s.language)
    }

    /// The lines' texts now.
    fn texts(&self) -> Texts {
        let prices = self.queue.prices();
        let language = self.language();
        Texts {
            prices: BUNDLES
                .iter()
                .map(|b| price_text(prices, b, language))
                .collect(),
            conset: conset_text(prices, language),
            status: self.queue.status_text(language),
            progress: self.queue.progress(),
        }
    }

    /// The window's frame.
    fn window(&self) -> Option<FrameId> {
        self.frames.as_ref().map(|f| f.window)
    }

    /// Opens the window at `lay` (`eden_ui::game::materials::open`) and
    /// keeps its controls.
    fn open(&mut self, tree: &mut Tree, lay: &Layout) {
        let texts = self.texts();
        let built = eden_ui::game::materials::open(tree, lay, &texts.prices, self.checks);
        self.buttons.clear();
        for (row, parts) in built.rows.iter().enumerate() {
            self.buttons.push((parts.check, row, CHECK_COLUMN));
            self.buttons.push((parts.buy, row, BUY_COLUMN));
        }
        self.buttons.push((built.cancel, STATUS_ROW, CHECK_COLUMN));
        self.bundle_icons = built.rows.iter().map(|p| p.image).collect();
        self.bundle_qty = built.rows.iter().map(|p| p.qty).collect();
        self.pickers = Some(built.pickers);
        self.tip = Some(built.tip);
        self.frames = Some(Frames {
            window: built.window,
            prices: built.rows.iter().map(|p| p.price).collect(),
            status: built.status,
            progress: built.progress,
            checks: built.checks,
        });
        self.texts = None;
        self.show(tree, &texts);
        self.restore(tree);
    }

    /// The lines' texts, the progress bar and the check boxes into their
    /// frames.
    fn show(&mut self, tree: &mut Tree, texts: &Texts) {
        let Some(f) = &self.frames else {
            return;
        };
        for (&id, on) in f.checks.iter().zip(self.checks) {
            set_check(tree, id, on);
        }
        if self.texts.as_ref() == Some(texts) {
            return;
        }
        for (&id, text) in f.prices.iter().zip(&texts.prices) {
            set_line(tree, id, text);
        }
        set_line(tree, f.status, &texts.status);
        set_progress(tree, f.progress, self.queue.fraction());
        self.texts = Some(texts.clone());
    }

    /// The kept values into the new controls.
    fn restore(&self, tree: &mut Tree) {
        let kept = self.kept;
        for (&id, &n) in self.bundle_qty.iter().zip(&kept.bundle) {
            set_box(tree, id, n);
        }
        let Some(lines) = self.pickers else {
            return;
        };
        for (i, line) in lines.iter().enumerate() {
            if let Some(d) =
                tree.control_mut::<eden_ui::game::widgets::drop_list::DropList>(line.list)
            {
                d.set_selected(kept.picked.get(i).copied().unwrap_or(0));
            }
            set_box(tree, line.qty, kept.picker_qty.get(i).copied().unwrap_or(1));
        }
    }

    /// The controls' values kept before they go.
    fn keep(&mut self, tree: &mut Tree) {
        for (slot, &id) in self.kept.bundle.iter_mut().zip(&self.bundle_qty) {
            if let Some(n) = box_qty(tree, id) {
                *slot = n;
            }
        }
        let Some(lines) = self.pickers else {
            return;
        };
        for (i, line) in lines.iter().enumerate() {
            if let Some(d) =
                tree.control_mut::<eden_ui::game::widgets::drop_list::DropList>(line.list)
                && let Some(slot) = self.kept.picked.get_mut(i)
            {
                *slot = d.selected();
            }
            if let Some(n) = box_qty(tree, line.qty)
                && let Some(slot) = self.kept.picker_qty.get_mut(i)
            {
                *slot = n;
            }
        }
    }

    /// The tip of the bundle image (or conset price text) under the
    /// pointer, else none.
    fn update_tip(&self, tree: &mut Tree) {
        let (Some(tip), Some(f)) = (self.tip, self.frames.as_ref()) else {
            return;
        };
        let conset = conset_text(self.queue.prices(), self.language());
        eden_ui::game::materials::update_tip(
            tree,
            tip,
            f.window,
            (&self.bundle_icons, &f.prices),
            &conset,
        );
    }

    /// Closes the window and forgets its controls.
    fn close_window(&mut self, tree: &mut Tree) {
        self.keep(tree);
        if let Some(f) = self.frames.take() {
            tree.remove(f.window);
        }
        self.texts = None;
        self.pickers = None;
        self.popups = [None; 2];
        self.pending.clear();
        self.bundle_qty.clear();
        self.bundle_icons.clear();
        self.tip = None;
        self.buttons.clear();
        self.click = None;
    }

    /// Each frame (with the resources) while it shows:
    /// the labels' widths; a change reopens it at the new widths (its
    /// values kept). Another language's lines show at once.
    pub(in crate::world_ui) fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        if self.frames.is_none() {
            return;
        }
        let language = res.strings().language();
        if self.samples.as_ref().is_none_or(|s| s.language != language) {
            self.samples = Some(Samples::new(language));
            let texts = self.texts();
            self.show(tree, &texts);
        }
        self.update_tip(tree);
        let scale = *tree.scale();
        let Some(labels) = self
            .samples
            .as_ref()
            .and_then(|s| Labels::measure(res, &scale, s))
        else {
            return;
        };
        if labels == self.labels {
            return;
        }
        self.labels = labels;
        self.close_window(tree);
        let lay = Layout::new(&scale, &labels);
        self.open(tree, &lay);
        if let Some(on) = self.shot_hover {
            self.hover_first(tree, on);
        }
    }

    /// The shot page's window (no trader; one Price
    /// Check queued, so the status line and its "Cancel" show).
    pub(in crate::world_ui) fn shot(tree: &mut Tree) -> Self {
        let mut host = Self::default();
        host.queue
            .enqueue(eden_client::qol::materials::slot::FEATHER);
        let lay = Layout::new(tree.scale(), &host.labels);
        host.open(tree, &lay);
        host
    }

    /// The shot page's pointer on the first bundle's
    /// image or price text (its tip shows).
    pub(in crate::world_ui) fn hover_first(&mut self, tree: &mut Tree, on: ShotHover) {
        self.shot_hover = Some(on);
        let first = match on {
            ShotHover::Image => self.bundle_icons.first(),
            ShotHover::Price => self.frames.as_ref().and_then(|f| f.prices.first()),
        };
        let Some(r) = first.and_then(|&id| tree.abs_rect(id)) else {
            return;
        };
        let k = tree.scale().px_per_unit;
        let _ = tree.input(eden_ui::game::GameInput::PointerMoved([
            (r.x + r.w * 0.5) * k,
            (r.y + r.h * 0.5) * k,
        ]));
    }

    /// Closes the shot page's window.
    pub(in crate::world_ui) fn close(mut self, tree: &mut Tree) {
        self.close_window(tree);
    }
}

impl super::super::WorldUi {
    /// Each frame: the trader's quotes into the queue, the queue's next
    /// request, the window and its clicks.
    #[allow(
        clippy::too_many_lines,
        reason = "one frame of the trader loop, step by step"
    )]
    pub(in crate::world_ui) fn materials_frame(&mut self, tree: &mut Tree) {
        let now = self.materials.now_ms();
        for (item, price) in self.hud.vendor.take_quotes() {
            self.materials.queue.on_quote(now, item, price);
        }
        if self.hud.vendor.take_trader_success() {
            self.materials.queue.on_complete();
        }
        let prefs = self.options.prefs();
        let on = |p| prefs.get(PrefId::Eden(p)) != 0;
        let (manage_gold, use_stock) = (
            on(EdenPref::MaterialsManageGold),
            on(EdenPref::MaterialsUseStock),
        );
        self.materials.checks = [manage_gold, use_stock];
        let (character, storage) = self
            .inventory_host
            .player_inventory()
            .map_or((0, 0), |i| (i.gold, i.gold_account));
        let wallet = Wallet {
            character,
            storage,
            manage_gold,
        };
        let items = self.hud.vendor.trader_buy_items();
        // A sell's item is on the Sell page.
        let sell_items = self.hud.vendor.trader_sell_items();
        let store = &self.inventory_host;
        let item_of = |slot: u8, kind: Kind| {
            let page = if kind == Kind::Sell {
                &sell_items
            } else {
                &items
            };
            page.iter().copied().find(|&id| {
                store
                    .item(id)
                    .and_then(eden_client::qol::storage_move::material_slot)
                    == Some(slot)
            })
        };
        // `CountItemByMaterialSlot`: the bags (Backpack..Bag 2), or up to
        // Storage 14 for the stock.
        let count = |slot: u8, last_bag: u8| -> u32 {
            let Some(inv) = store.player_inventory() else {
                return 0;
            };
            inv.bags
                .iter()
                .filter(|b| b.slot.is_some_and(|s| s.0 <= last_bag))
                .flat_map(|b| b.items.iter().flatten())
                .filter_map(|&id| store.item(id))
                .filter(|it| eden_client::qol::storage_move::material_slot(it) == Some(slot))
                .map(|it| u32::from(it.quantity))
                .sum()
        };
        let step =
            self.materials
                .queue
                .advance_with(now, !items.is_empty(), item_of, wallet, |s| {
                    count(s, BAGS_LAST)
                });
        // The stock, only on a click (the next frame's buy reads it).
        let stocks: Option<Vec<[u32; 2]>> = self.materials.click.is_some().then(|| {
            BUNDLES
                .iter()
                .map(|b| b.parts.map(|(m, _)| count(m, STOCK_LAST)))
                .collect()
        });
        // Every material's stock, only with a picker notify waiting.
        let stock_all: Option<Vec<u32>> = (!self.materials.pending.is_empty()).then(|| {
            (0..u8::try_from(SLOTS).unwrap_or(u8::MAX))
                .map(|m| count(m, STOCK_LAST))
                .collect()
        });
        match step {
            QuoteStep::Withdraw => {
                let orders: Vec<_> =
                    eden_client::qol::gold_move::withdraw(0, (wallet.character, wallet.storage))
                        .map(eden_client::qol::gold_move::transfer)
                        .into_iter()
                        .collect();
                tracing::info!(
                    orders = orders.len(),
                    "materials: gold withdrawn (CtoS 124)"
                );
                self.inventory_host.push_orders(orders);
            }
            QuoteStep::Deposit => {
                let orders: Vec<_> =
                    eden_client::qol::gold_move::deposit(0, (wallet.character, wallet.storage))
                        .map(eden_client::qol::gold_move::transfer)
                        .into_iter()
                        .collect();
                tracing::info!(
                    orders = orders.len(),
                    "materials: gold deposited (CtoS 124)"
                );
                self.inventory_host.push_orders(orders);
            }
            QuoteStep::Sell { item, price } => {
                tracing::info!(item, price, "materials: sold at the quote (CtoS 74)");
                self.requests
                    .push(super::super::WorldRequest::Item(ItemOrder::Transact(
                        TransactCommand::Quoted {
                            service: service::TRADE_SELL,
                            item,
                            price,
                        }
                        .order(),
                    )));
            }
            QuoteStep::RequestSell(item) => {
                tracing::info!(item, "materials: trader sell quote (CtoS 76) sent");
                self.requests
                    .push(super::super::WorldRequest::Item(ItemOrder::Transact(
                        TransactCommand::Quote {
                            service: service::TRADE_SELL,
                            item,
                        }
                        .order(),
                    )));
            }
            QuoteStep::Buy { item, price } => {
                tracing::info!(item, price, "materials: bought at the quote (CtoS 74)");
                self.requests
                    .push(super::super::WorldRequest::Item(ItemOrder::Transact(
                        TransactCommand::Quoted {
                            service: service::TRADE_BUY,
                            item,
                            price,
                        }
                        .order(),
                    )));
            }
            QuoteStep::Request(item) => {
                tracing::info!(item, "materials: trader quote (CtoS 76) sent");
                self.requests
                    .push(super::super::WorldRequest::Item(ItemOrder::Transact(
                        TransactCommand::Quote {
                            service: service::TRADE_BUY,
                            item,
                        }
                        .order(),
                    )));
            }
            QuoteStep::Cancelled(why) => tracing::warn!(?why, "materials: quotes cancelled"),
            QuoteStep::Idle => {}
        }
        // `Cancel(error)`'s `Log::Warning`: a local line in the warning
        // colour (a quote's or the queue's failure).
        if let Some(why) = self.materials.queue.take_warning()
            && let Some(units) = why.chat_body(self.chat_language())
        {
            use eden_client::chat::CommType;
            self.chat.system_line(CommType::Warning.wire(), units);
        }
        let shown = self.options.pref(PrefId::Eden(EdenPref::MaterialsWindow)) != 0;
        let host = &mut self.materials;
        if std::mem::take(&mut host.closed) || !shown {
            host.close_window(tree);
            if shown {
                self.options
                    .set_pref(PrefId::Eden(EdenPref::MaterialsWindow), 0);
            }
            return;
        }
        if let Some((row, col)) = host.click.take() {
            if let Some(b) = BUNDLES.get(row) {
                if col == BUY_COLUMN {
                    let stock = stocks
                        .as_ref()
                        .and_then(|s| s.get(row).copied())
                        .unwrap_or_default();
                    // The row's own quantity.
                    let qty = host
                        .bundle_qty
                        .get(row)
                        .and_then(|&id| box_qty(tree, id))
                        .unwrap_or(1);
                    for slot in bundle_purchases(b, qty, stock, use_stock) {
                        host.queue.enqueue_buy(slot);
                    }
                } else {
                    for (slot, _) in b.parts {
                        host.queue.enqueue(slot);
                    }
                }
            } else if row == STATUS_ROW {
                host.queue.cancel();
            }
        }
        // The picker lines' notifies (the drop lists routed here).
        for n in std::mem::take(&mut host.pending) {
            let Some(lines) = host.pickers else {
                break;
            };
            let routed = eden_ui::game::widgets::drop_list::route(tree, n);
            for (popup, line) in host.popups.iter_mut().zip(&lines) {
                *popup = tree.popup_of(line.list);
            }
            let Some(Notify::Activated(id)) = routed else {
                continue;
            };
            for (i, line) in lines.iter().enumerate() {
                let (to_buy, to_sell) = (id == line.buy, id == line.sell);
                if !(to_buy || to_sell) {
                    continue;
                }
                let picked = tree
                    .control_mut::<eden_ui::game::widgets::drop_list::DropList>(line.list)
                    .map_or(0, |d| d.selected());
                let Some(&slot) = line_slots(i).get(picked) else {
                    continue;
                };
                let qty = box_qty(tree, line.qty).unwrap_or(1);
                if to_buy {
                    let stock = stock_all
                        .as_ref()
                        .and_then(|s| s.get(usize::from(slot)).copied())
                        .unwrap_or(0);
                    for _ in 0..units_to_buy(slot, qty, stock, use_stock) {
                        host.queue.enqueue_buy(slot);
                    }
                } else {
                    for _ in 0..qty.min(eden_client::qol::materials::MAX_UNITS) {
                        host.queue.enqueue_sell(slot);
                    }
                }
            }
        }
        if host.frames.is_some() {
            let texts = host.texts();
            host.show(tree, &texts);
        } else {
            let lay = Layout::new(tree.scale(), &host.labels);
            host.open(tree, &lay);
        }
    }

    /// The window's row clicks and close box. A picker line's
    /// notify (or its open drop list's) waits for the frame.
    pub(in crate::world_ui) fn materials_notify(&mut self, n: Notify) -> bool {
        let Some(window) = self.materials.window() else {
            return false;
        };
        let id = match n {
            Notify::Activated(id) | Notify::EditChanged(id) | Notify::Selected { id, .. } => {
                Some(id)
            }
            _ => None,
        };
        let host = &self.materials;
        // A bundle row's quantity box keeps its own text.
        if id.is_some_and(|id| host.bundle_qty.contains(&id)) {
            return true;
        }
        // A settings check box: its setting (GWToolbox's `settings`, the
        // options' switch).
        if let Notify::CheckedOn(id) | Notify::CheckedOff(id) = n
            && let Some(i) = host
                .frames
                .as_ref()
                .and_then(|f| f.checks.iter().position(|&c| c == id))
        {
            let pref = if i == 0 {
                EdenPref::MaterialsManageGold
            } else {
                EdenPref::MaterialsUseStock
            };
            let on = matches!(n, Notify::CheckedOn(_));
            self.options.set_pref(PrefId::Eden(pref), u32::from(on));
            if let Some(c) = self.materials.checks.get_mut(i) {
                *c = on;
            }
            return true;
        }
        let ours = id.is_some_and(|id| {
            host.pickers.is_some_and(|l| l.iter().any(|p| p.owns(id)))
                || host.popups.contains(&Some(id))
        });
        if ours {
            if !matches!(n, Notify::EditChanged(_)) {
                self.materials.pending.push(n);
            }
            return true;
        }
        // A row's button.
        if let Some(&(_, row, col)) = id
            .filter(|_| matches!(n, Notify::Activated(_)))
            .and_then(|id| host.buttons.iter().find(|b| b.0 == id))
        {
            self.materials.click = Some((row, col));
            return true;
        }
        if n == Notify::CloseClicked(window) {
            self.materials.closed = true;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use eden_client::options::{EdenPref, PrefId};
    use eden_ui::game::materials::FRAME_NAME;
    use eden_ui::game::{ScaleInputs, Tree, UiScale, UiScaleLevel};

    use super::super::super::WorldUi;

    /// A tree at `level` on `screen`, and a world UI whose materials window has
    /// its clock set and is off.
    fn closed(level: UiScaleLevel, screen: [u32; 2]) -> (Tree, WorldUi) {
        let res = eden_ui::game::test_support::resources();
        let tree = Tree::new(UiScale::new(
            ScaleInputs::desktop(level),
            &res.heights(0),
            screen,
        ));
        let mut ui = WorldUi::default();
        ui.materials.now_at = Some(0);
        (tree, ui)
    }

    /// [`closed`] with the window switched on and one frame run.
    fn opened(level: UiScaleLevel, screen: [u32; 2]) -> (Tree, WorldUi) {
        let (mut tree, mut ui) = closed(level, screen);
        ui.options
            .set_pref(PrefId::Eden(EdenPref::MaterialsWindow), 1);
        ui.materials_frame(&mut tree);
        (tree, ui)
    }

    /// The window follows its switch: hidden by default, five bundle rows
    /// with their price lines and the conset line when on; nothing is asked
    /// without a trader. Fails when the switch is not read.
    #[test]
    fn the_materials_window_follows_its_switch() {
        let (mut tree, mut ui) = closed(UiScaleLevel::Normal, [1280, 800]);
        let root = tree.root();
        ui.materials_frame(&mut tree);
        assert_eq!(tree.find_child_by_name(root, FRAME_NAME), None);
        ui.options
            .set_pref(PrefId::Eden(EdenPref::MaterialsWindow), 1);
        ui.materials_frame(&mut tree);
        assert!(tree.find_child_by_name(root, FRAME_NAME).is_some());
        let texts = ui.materials.texts.clone().expect("shown");
        assert_eq!(texts.prices.len(), 5, "five bundles");
        assert!(texts.prices.iter().all(|p| p.starts_with("Price:")));
        assert!(texts.conset.starts_with("Full Conset Price"));
        assert_eq!(texts.status, "Ready [0 / 0]", "nothing pending");
        // A quantity box per bundle row, its own
        // text kept (claimed, not a row click).
        assert_eq!(ui.materials.bundle_qty.len(), 5);
        assert_eq!(ui.materials.buttons.len(), 11, "two per bundle and Cancel");
        let first = ui.materials.bundle_qty[0];
        assert!(ui.materials_notify(eden_ui::game::Notify::EditChanged(first)));
        assert!(ui.materials.click.is_none() && ui.materials.pending.is_empty());
        // A Price Check without a trader: queued, nothing sent.
        ui.materials
            .queue
            .enqueue(eden_client::qol::materials::slot::FEATHER);
        ui.materials_frame(&mut tree);
        assert_eq!(
            ui.take_requests(),
            Vec::<eden_feeds::world_request::WorldRequest>::new()
        );
        assert_eq!(
            ui.materials.texts.as_ref().map(|t| t.status.clone()),
            Some("Working [0 / 1]".to_owned()),
            "the status line"
        );
    }

    /// The window's bottom is GWToolbox's order: the
    /// picker lines, then the status line (text over the drop list's column,
    /// the bar over the quantity box's, "Cancel" over "Buy" and "Sell"),
    /// then the two check boxes; a box's click sets its setting, and the
    /// setting changed in the options ticks the box. A queue failure leaves
    /// one warning line in the chat. Fails when the check notify is not taken
    /// (`materials_notify` passing it on).
    #[test]
    fn the_status_line_and_check_boxes_follow_the_picker_lines() {
        use eden_ui::game::widgets::check_box::CheckBox;
        for level in UiScaleLevel::ALL {
            let (mut tree, mut ui) = opened(level, [1600, 1600]);
            let window = ui.materials.window().expect("shown");
            let off = eden_ui::game::form::row_mismatches(&tree, window);
            assert_eq!(off, Vec::<String>::new(), "{level:?}");
            let f = ui.materials.frames.clone().expect("frames");
            let lines = ui.materials.pickers.expect("pickers");
            let rect = |id| tree.rect(id).expect("a frame");
            let (status, bar, cancel) = (rect(f.status), rect(f.progress), rect(cancel_id(&ui)));
            let (list, qty, buy, sell) = (
                rect(lines[1].list),
                rect(lines[1].qty),
                rect(lines[1].buy),
                rect(lines[1].sell),
            );
            assert!(status.y > list.y, "{level:?}: under the picker lines");
            assert!((status.x - list.x).abs() < 0.01, "{level:?}");
            assert!((bar.x - qty.x).abs() < 0.01 && (bar.w - qty.w).abs() < 0.01);
            assert!((cancel.x - buy.x).abs() < 0.01, "{level:?}");
            assert!(cancel.right() >= sell.right() - 0.01, "{level:?}");
            assert!(tree.shown(cancel_id(&ui)), "Cancel always shows");
            let (gold, stock) = (rect(f.checks[0]), rect(f.checks[1]));
            assert!(gold.y > status.y && stock.y > gold.y, "{level:?}");
            assert!(
                stock.bottom() <= tree.rect(window).expect("w").h,
                "{level:?}: {stock:?} {:?}",
                tree.rect(window)
            );
            // A click on "Use stock" sets the setting.
            let checked = tree
                .control_mut::<CheckBox>(f.checks[1])
                .map(|c| {
                    c.set_checked(true);
                    c.checked()
                })
                .expect("a box");
            assert!(checked);
            assert!(ui.materials_notify(eden_ui::game::Notify::CheckedOn(f.checks[1])));
            let pref = |ui: &WorldUi, p| ui.options.pref(PrefId::Eden(p));
            assert_eq!(pref(&ui, EdenPref::MaterialsUseStock), 1);
            // The options' switch ticks the other box.
            ui.options
                .set_pref(PrefId::Eden(EdenPref::MaterialsManageGold), 1);
            ui.materials_frame(&mut tree);
            let ticked = tree
                .control_mut::<CheckBox>(f.checks[0])
                .map(|c| c.checked());
            assert_eq!(ticked, Some(true), "{level:?}");
        }
    }

    fn cancel_id(ui: &WorldUi) -> eden_ui::game::FrameId {
        ui.materials
            .buttons
            .iter()
            .find(|b| b.1 == super::STATUS_ROW)
            .map(|b| b.0)
            .expect("Cancel")
    }

    /// A failure of the queue (no trader item for the material) leaves
    /// GWToolbox's warning once in the chat. Fails when the warning is not
    /// taken.
    #[test]
    fn a_queue_failure_warns_in_the_chat() {
        let (mut tree, mut ui) = closed(UiScaleLevel::Normal, [1280, 800]);
        ui.materials
            .queue
            .enqueue(eden_client::qol::materials::slot::BONE);
        // No trader open: nothing asked, nothing warned.
        ui.materials_frame(&mut tree);
        assert_eq!(ui.materials.queue.take_warning(), None);
        // A failure the queue reports (as a trader without the item would).
        ui.materials.queue.cancel();
        ui.materials
            .queue
            .enqueue(eden_client::qol::materials::slot::BONE);
        let _ = ui.materials.queue.step(0, true, |_| None);
        let before = ui.chat.queued();
        ui.materials_frame(&mut tree);
        assert_eq!(ui.chat.queued(), before + 1, "one warning line");
        ui.materials_frame(&mut tree);
        assert_eq!(ui.chat.queued(), before + 1, "once");
    }

    /// At every interface size each bundle row is
    /// GWToolbox's (`Draw` 494-535): the image square, two form rows tall,
    /// at the left; the price line and "Price Check" on the first line, the
    /// quantity box (from the price's left) and "Buy" under them on the
    /// second; the buttons at the right, at least their labels; every edit
    /// on its buttons' rows (`form::row_mismatches`); a button click is the
    /// row's (a screen tall enough that no row scrolls under the lines
    /// below). Fails with the second line at the first's `y` (one-line rows).
    #[test]
    fn each_bundle_row_is_two_lines_beside_its_image() {
        for level in UiScaleLevel::ALL {
            let (mut tree, mut ui) = closed(level, [1600, 1600]);
            let form = eden_ui::game::form::Form::at(tree.scale());
            ui.materials.labels = super::Labels {
                price_check: 150.0,
                buy: 90.0,
                price: 240.0,
                ..super::Labels::default()
            };
            ui.options
                .set_pref(PrefId::Eden(EdenPref::MaterialsWindow), 1);
            ui.materials_frame(&mut tree);
            let window = ui.materials.window().expect("shown");
            let off = eden_ui::game::form::row_mismatches(&tree, window);
            assert_eq!(off, Vec::<String>::new(), "{level:?}");
            let rect = |id| tree.rect(id).expect("a frame");
            let prices = ui.materials.frames.as_ref().expect("frames").prices.clone();
            for row in 0..5 {
                let (check, buy) = (
                    rect(ui.materials.buttons[2 * row].0),
                    rect(ui.materials.buttons[2 * row + 1].0),
                );
                let (image, price, qty) = (
                    rect(ui.materials.bundle_icons[row]),
                    rect(prices[row]),
                    rect(ui.materials.bundle_qty[row]),
                );
                for b in [check, buy] {
                    assert!((b.h - form.row_h).abs() < 0.01, "{level:?}");
                    assert!(b.w >= 170.0, "{level:?}: {b:?}");
                }
                let tall = form.row_h.mul_add(2.0, eden_ui::game::form::ROW_GAP);
                assert!((image.w - tall).abs() < 0.01 && (image.h - tall).abs() < 0.01);
                assert!(
                    (image.y - check.y).abs() < 0.01,
                    "{level:?}: the image's top"
                );
                assert!(image.right() < price.x && (price.x - qty.x).abs() < 0.01);
                assert!((price.y - check.y).abs() < 0.01, "{level:?}: line 1");
                assert!(
                    (buy.y - check.y - form.pitch()).abs() < 0.01,
                    "{level:?}: line 2"
                );
                assert!((buy.x - check.x).abs() < 0.01, "{level:?}: one column");
                assert!(
                    price.right() <= check.x && qty.right() <= buy.x,
                    "{level:?}"
                );
                assert!(
                    price.w >= 240.0 - 0.01,
                    "{level:?}: the widest price holds: {price:?}"
                );
            }
            let id = ui.materials.buttons[1].0;
            assert!(ui.materials_notify(eden_ui::game::Notify::Activated(id)));
            assert_eq!(ui.materials.click, Some((0, super::BUY_COLUMN)));
        }
    }

    /// The window stays on a short screen (its
    /// rows scroll) and each image is its bundle's item (GWToolbox's
    /// textures' file ids). Fails at Level4 when `open_window` is not cut to
    /// the screen.
    #[test]
    fn the_window_fits_the_screen_and_shows_each_bundles_image() {
        use eden_client::qol::materials::BUNDLES;
        for level in UiScaleLevel::ALL {
            let (mut tree, ui) = opened(level, [1280, 800]);
            let window = ui.materials.window().expect("shown");
            let r = tree.rect(window).expect("a window");
            let screen = tree.scale().screen;
            assert!(
                r.y >= 0.0 && r.bottom() <= screen[1] + 0.01,
                "{level:?}: {r:?}"
            );
            let icons = ui.materials.bundle_icons.clone();
            assert_eq!(icons.len(), BUNDLES.len(), "{level:?}");
            for (&id, b) in icons.iter().zip(&BUNDLES) {
                let file = tree
                    .control_mut::<eden_ui::game::materials::ItemImage>(id)
                    .map(|i| i.item.file_id);
                assert_eq!(file, Some(b.icon_file));
            }
        }
    }

    /// Each bundle's tip is GWToolbox's, its name over
    /// its two materials; it shows while the bundle's image is hovered, on
    /// the window's client area, and hides when the pointer leaves.
    /// Fails when the hovered image is not looked up (tip never shown).
    #[test]
    fn a_bundle_image_tip_names_the_bundle_and_its_materials() {
        use eden_client::qol::materials::BUNDLES;
        use eden_client::ui_art::{RichText, RunContent};
        use eden_client::ui_strings::StringKey;
        use eden_ui::game::materials::bundle_tip_lines;
        use eden_ui::game::text::LabelText;
        let plain = |t: &RichText| -> String {
            t.runs
                .iter()
                .filter_map(|r| match &r.content {
                    RunContent::Text(c) => Some(c.iter().collect::<String>()),
                    RunContent::Slot(_) => None,
                })
                .collect()
        };
        // A line's text, or its string's key.
        let keys = |lines: &[LabelText]| -> Vec<String> {
            lines
                .iter()
                .map(|l| match l {
                    LabelText::Client(slot) => format!("{:?}", slot.key()),
                    l => l.authored().map_or_default(plain),
                })
                .collect()
        };
        let id = |k: Option<StringKey>| format!("{:?}", k.expect("a key"));
        let and = |a, b| id(StringKey::nested(1067, &[a, b]));
        let lines = BUNDLES.each_ref().map(|b| keys(&bundle_tip_lines(b)));
        // Essence of Celerity; Feather and Pile of Glittering Dust.
        assert_eq!(lines[0], [id(Some(StringKey::Id(75121))), and(2539, 2535)]);
        // The game names no powerstone: GWToolbox's name. Granite Slab.
        assert_eq!(
            lines[3],
            ["Powerstone of Courage".to_owned(), and(2561, 2535)]
        );
        // Plant Fiber and Bone.
        assert_eq!(lines[4][1], and(2540, 2527));
        let (mut tree, ui) = opened(UiScaleLevel::Normal, [1280, 800]);
        let tip = ui.materials.tip.expect("a tip frame");
        let k = tree.scale().px_per_unit;
        let point = |tree: &mut Tree, r: eden_ui::game::Rect| {
            let _ = tree.input(eden_ui::game::GameInput::PointerMoved([
                (r.x + r.w / 2.0) * k,
                (r.y + r.h / 2.0) * k,
            ]));
        };
        let id = ui.materials.bundle_icons[3];
        let r = tree.abs_rect(id).expect("shown");
        point(&mut tree, r);
        ui.materials.update_tip(&mut tree);
        assert!(tree.shown(tip));
        let shown = tree
            .control_mut::<eden_ui::game::materials::BundleTip>(tip)
            .map(|t| (keys(&t.lines), t.owner));
        assert_eq!(shown, Some((lines[3].clone(), Some(r))));
        point(&mut tree, eden_ui::game::Rect::new(1200.0, 780.0, 1.0, 1.0));
        ui.materials.update_tip(&mut tree);
        assert!(!tree.shown(tip), "hidden off the image");
        // The first three price texts' tip is the conset's price; the
        // powerstone's has none (`FullConsPriceTooltip` after three rows).
        let prices = ui.materials.frames.as_ref().expect("shown").prices.clone();
        let r = tree.abs_rect(prices[2]).expect("shown");
        point(&mut tree, r);
        ui.materials.update_tip(&mut tree);
        let shown = tree
            .control_mut::<eden_ui::game::materials::BundleTip>(tip)
            .map(|t| keys(&t.lines));
        assert_eq!(shown, Some(vec!["Full Conset Price: -".to_owned()]));
        assert!(tree.shown(tip));
        let r = tree.abs_rect(prices[3]).expect("shown");
        point(&mut tree, r);
        ui.materials.update_tip(&mut tree);
        assert!(!tree.shown(tip), "no tip on the powerstone's price");
    }

    /// A bundle row's quantity, the picker lines'
    /// materials and quantities survive a close and reopen (GWToolbox's
    /// statics); a fresh host starts at 1 and the first material.
    /// Fails without `keep` in `close_window`.
    #[test]
    fn the_quantities_and_materials_survive_a_reopen() {
        use eden_ui::game::widgets::drop_list::DropList;
        use eden_ui::game::widgets::edit_box::EditBox;
        let (mut tree, mut ui) = closed(UiScaleLevel::Normal, [1280, 800]);
        let on = |ui: &mut WorldUi, v| {
            ui.options
                .set_pref(PrefId::Eden(EdenPref::MaterialsWindow), v);
        };
        on(&mut ui, 1);
        ui.materials_frame(&mut tree);
        let lines = ui.materials.pickers.expect("two picker lines");
        let num = |tree: &mut Tree, id| tree.control_mut::<EditBox>(id).and_then(|e| e.number());
        let pick = |tree: &mut Tree, id| tree.control_mut::<DropList>(id).map(|d| d.selected());
        assert_eq!(num(&mut tree, ui.materials.bundle_qty[2]), Some(1));
        assert_eq!(pick(&mut tree, lines[1].list), Some(0));
        if let Some(e) = tree.control_mut::<EditBox>(ui.materials.bundle_qty[2]) {
            e.set_number(7);
        }
        if let Some(e) = tree.control_mut::<EditBox>(lines[0].qty) {
            e.set_number(25);
        }
        if let Some(d) = tree.control_mut::<DropList>(lines[1].list) {
            d.set_selected(3);
        }
        on(&mut ui, 0);
        ui.materials_frame(&mut tree);
        assert!(ui.materials.window().is_none());
        on(&mut ui, 1);
        ui.materials_frame(&mut tree);
        let lines = ui.materials.pickers.expect("reopened");
        assert_eq!(num(&mut tree, ui.materials.bundle_qty[2]), Some(7));
        assert_eq!(num(&mut tree, ui.materials.bundle_qty[0]), Some(1));
        assert_eq!(num(&mut tree, lines[0].qty), Some(25));
        assert_eq!(num(&mut tree, lines[1].qty), Some(1));
        assert_eq!(pick(&mut tree, lines[1].list), Some(3));
        assert_eq!(pick(&mut tree, lines[0].list), Some(0));
    }

    /// The window opens with its two picker lines;
    /// the common line's "Sell" queues its quantity of the picked material,
    /// its "Buy" `units_to_buy` (no stock). Fails when the pickers' notifies
    /// are not taken (`materials_notify` passing them on).
    #[test]
    fn the_picker_lines_queue_sells_and_buys() {
        let (mut tree, mut ui) = opened(UiScaleLevel::Normal, [1280, 800]);
        let lines = ui.materials.pickers.expect("two picker lines");
        if let Some(e) = tree.control_mut::<eden_ui::game::widgets::edit_box::EditBox>(lines[0].qty)
        {
            e.set_number(3);
        }
        assert!(ui.materials_notify(eden_ui::game::Notify::Activated(lines[0].sell)));
        ui.materials_frame(&mut tree);
        assert_eq!(ui.materials.queue.pending(), 3, "three units to sell");
        ui.materials.queue.cancel();
        assert!(ui.materials_notify(eden_ui::game::Notify::Activated(lines[1].buy)));
        ui.materials_frame(&mut tree);
        assert_eq!(ui.materials.queue.pending(), 1, "the rare line's 1");
    }
}
