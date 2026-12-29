//! The inventory host's half of GWToolbox's
//! `ItemClickCallback` extras (`eden_client::qol::storage_move::on_click`):
//! Shift+Ctrl's quantity prompt (a Shift drag's too, `bag_drop`), the kit
//! Ctrl+clicks, and the trade window's double click / Alt+click. The
//! world decides; the host opens prompts, starts jobs and offers.

use eden_client::inventory::tools::{IdentifyAll, IdentifyFilter, SalvageFilter};
use eden_client::inventory::{BagId, BagSlot, ItemOrder};
use eden_client::qol::storage_move::{self, bag_slot};
use eden_ui::game::item_drop::DropChoice;
use eden_ui::game::item_split::QuantityBox;
use eden_ui::game::{Notify, Tree};

use super::{InventoryHost, Job};

/// The texts of the client's own move prompt.
pub(super) mod text {
    /// The prompt's OK.
    pub(crate) const MOVE_OK: u32 = 0x80ae;
    /// The prompt's question.
    pub(crate) const MOVE_PROMPT: u32 = 0x80b1;
}

/// The host's state for the extras.
#[derive(Debug, Default)]
pub(super) struct ClickState {
    /// The open move prompt: Shift+Ctrl's click or a Shift drag's drop.
    pub(super) split: Option<QuantityBox>,
    /// The drop's place; `None` for the click, whose place the world picks.
    split_to: Option<(BagId, u8)>,
    /// The click's accepted `(item, quantity)`s, for the world's `MoveItem`.
    pub(super) split_moves: Vec<(u32, u16)>,
    /// The double click is the trade offer's (the world's switch, an
    /// outpost trade open).
    intercept_double_click: bool,
    /// The items double-clicked while intercepted.
    double_clicks: Vec<u32>,
    /// `pending_item_move_for_trade`: moved to the carried bags, offered
    /// when it lands.
    pending_trade: Option<u32>,
    /// The Salvage All prompt.
    pub(super) salvage: super::salvage_prompt::PromptState,
    /// `GetInstanceType == Outpost` this frame (`None`
    /// loading), for the slot menu's two switches.
    pub(super) outpost: Option<bool>,
    /// Shift held this frame (`trade_whole_stacks` and a drop ask then).
    pub(super) shift: bool,
}

#[cfg(any(test, feature = "test-support"))]
impl InventoryHost {
    /// A bag click on `item` (tests).
    pub fn push_click(&mut self, item: u32) {
        self.clicks.push(item);
    }

    /// A double click on `item` as a bag page's (tests): `true` when the
    /// trade took it.
    pub fn double_click(&mut self, item: u32) -> bool {
        self.take_double_click(item)
    }

    /// The item the move prompt is open for (tests).
    pub fn split_item(&self) -> Option<u32> {
        self.storage_click.split.as_ref().map(|b| b.model.item)
    }

    /// The move prompt's OK with `quantity` (tests: its `Drop` arm).
    pub fn accept_split(&mut self, tree: &mut Tree, quantity: u16) {
        self.take_split(tree, quantity);
    }

    /// Whether an Identify All job runs (tests).
    pub const fn identifying(&self) -> bool {
        matches!(self.job, Some(Job::Identify(_)))
    }

    /// Whether a Salvage All job runs (tests).
    pub const fn salvaging(&self) -> bool {
        matches!(self.job, Some(Job::Salvage(_)))
    }
}

impl InventoryHost {
    /// This frame's instance type (`None` loading) and Shift.
    pub const fn set_click_context(&mut self, outpost: Option<bool>, shift: bool) {
        self.storage_click.outpost = outpost;
        self.storage_click.shift = shift;
    }

    /// GWToolbox's `InventoryManager.cpp` 2603–2609: the slot menu opens unless
    /// its instance type's switch is off.
    pub(super) const fn slot_menu_here(&self) -> bool {
        let [explorable, outpost] = self.features.menu_in;
        match self.storage_click.outpost {
            Some(true) => outpost,
            Some(false) => explorable,
            None => true,
        }
    }

    /// The item overlay draws here
    /// (`InventoryOverlayWidget::Draw` 105-116: an outpost's or an
    /// explorable area's switch; no instance known yet, as the slot menu,
    /// drawn: the bags are not shown while loading).
    pub(super) const fn overlay_here(&self) -> bool {
        let [explorable, outpost] = self.features.overlay_in;
        match self.storage_click.outpost {
            Some(true) => outpost,
            Some(false) => explorable,
            None => true,
        }
    }

    /// `trade_whole_stacks` (`OnChooseQuantityPopupUIMessage` 872–890): the
    /// trade's quantity prompt is skipped for the whole stack unless Shift
    /// is held.
    pub(super) const fn offers_whole_stack(&self) -> bool {
        self.features.whole_stacks && !self.storage_click.shift
    }

    /// The world's double-click switch for this frame.
    pub const fn set_trade_double_click(&mut self, on: bool) {
        self.storage_click.intercept_double_click = on;
    }

    /// A double click on `item`: `true` when it is the trade offer's (the
    /// client's own use is blocked).
    pub(super) fn take_double_click(&mut self, item: u32) -> bool {
        if !self.storage_click.intercept_double_click {
            return false;
        }
        self.storage_click.double_clicks.push(item);
        true
    }

    /// The items double-clicked for the trade since the last call.
    pub fn take_double_clicks(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.storage_click.double_clicks)
    }

    /// Shift+Ctrl's accepted quantities since the last call.
    pub fn take_split_moves(&mut self) -> Vec<(u32, u16)> {
        std::mem::take(&mut self.storage_click.split_moves)
    }

    /// `prompt_split_stack(item)`: the client's move prompt over the stack.
    pub fn prompt_split(&mut self, tree: &mut Tree, item: u32) {
        self.open_split(tree, item, None);
    }

    /// The move prompt for `item`, with the place its drop was over.
    pub(super) fn open_split(&mut self, tree: &mut Tree, item: u32, to: Option<(BagId, u8)>) {
        let Some(count) = self.store.item(item).map(|i| i.quantity) else {
            return;
        };
        if let Some(old) = self.storage_click.split.take() {
            old.close(tree);
        }
        self.storage_click.split_to = to;
        self.storage_click.split = Some(QuantityBox::open_with(
            tree,
            item,
            count,
            text::MOVE_OK,
            text::MOVE_PROMPT,
        ));
    }

    /// The move prompt's notifies: OK queues the quantity; `true` when the
    /// notify was the prompt's.
    pub(super) fn split_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(choice) = self
            .storage_click
            .split
            .as_mut()
            .and_then(|b| b.notify(tree, n))
        else {
            return false;
        };
        match choice {
            DropChoice::Drop(quantity) => self.take_split(tree, quantity),
            DropChoice::Cancel => {
                if let Some(b) = self.storage_click.split.take() {
                    b.close(tree);
                }
            }
            DropChoice::Consumed => {}
        }
        true
    }

    /// The move prompt's OK: a drop's part moves to its place, the click's
    /// is the world's.
    fn take_split(&mut self, tree: &mut Tree, quantity: u16) {
        let Some(b) = self.storage_click.split.take() else {
            return;
        };
        let item = b.model.item;
        b.close(tree);
        match self.storage_click.split_to.take() {
            Some(to) => self.move_part(item, quantity, to),
            None => self.storage_click.split_moves.push((item, quantity)),
        }
    }

    /// Ctrl on an identification kit: `IdentifyAll(All)` with it.
    pub fn identify_all_with(&mut self, kit: u32) {
        self.job = Some(Job::Identify(IdentifyAll::new(
            kit,
            IdentifyFilter::All,
            self.features.identify_greens,
        )));
    }

    /// Ctrl on a salvage kit: GWToolbox's `SalvageAll(GoldAndLower)`, the
    /// Salvage All prompt over gold and lower.
    pub fn ask_salvage_all(&mut self, tree: &mut Tree, kit: u32) {
        self.ask_salvage(tree, kit, SalvageFilter::GoldAndLower);
    }

    /// `CanOfferToTrade` for `item`
    /// (`storage_move::can_offer_to_trade`).
    pub fn can_offer(&self, item: u32) -> bool {
        self.store
            .item(item)
            .is_some_and(|i| storage_move::can_offer_to_trade(item, i, self.store.trade()))
    }

    /// The trade offer (`ItemClickCallback` 2641–2649): an item in the
    /// inventory is offered (the cart's own quantity prompt for a stack);
    /// any other first moves to the carried bags. The orders it needs.
    pub fn offer_to_trade(&mut self, tree: &mut Tree, item: u32) -> Vec<ItemOrder> {
        let Some(inv) = self.store.player() else {
            return Vec::new();
        };
        let lookup = |i: u32| self.store.item(i);
        match storage_move::to_carried_for_trade(item, inv, &lookup) {
            None => {
                self.offer(tree, item);
                Vec::new()
            }
            Some(orders) if orders.is_empty() => {
                tracing::info!("trade offer: no carried slot for the item");
                Vec::new()
            }
            Some(orders) => {
                self.storage_click.pending_trade = Some(item);
                orders
            }
        }
    }

    /// After an inventory change: a pending trade item that reached the
    /// carried bags is offered; one gone is dropped.
    pub(super) fn follow_trade_move(&mut self, tree: &mut Tree) {
        let Some(item) = self.storage_click.pending_trade else {
            return;
        };
        let Some(bag) = self
            .store
            .player()
            .and_then(|inv| inv.bags.iter().find(|b| b.items.contains(&Some(item))))
            .map(|b| b.slot)
        else {
            self.storage_click.pending_trade = None;
            return;
        };
        if bag.is_some_and(|BagSlot(b)| b <= bag_slot::BAG_2) {
            self.storage_click.pending_trade = None;
            self.offer(tree, item);
        }
    }
}

#[cfg(test)]
mod overlay_tests {
    use super::InventoryHost;

    /// The item overlay follows "Show overlay
    /// in outpost" / "Show overlay explorable" for the instance type, both
    /// on by default. Catches a switch doing nothing.
    #[test]
    fn the_item_overlay_follows_its_instance_switches() {
        let mut host = InventoryHost::default();
        host.set_click_context(Some(true), false);
        assert!(host.overlay_here(), "outpost, on by default");
        host.features.overlay_in = [true, false];
        assert!(!host.overlay_here(), "outpost off");
        host.set_click_context(Some(false), false);
        assert!(host.overlay_here(), "explorable on");
        host.features.overlay_in = [false, true];
        assert!(!host.overlay_here(), "explorable off");
    }
}
