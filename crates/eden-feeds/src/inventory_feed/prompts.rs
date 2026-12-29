//! The questions before an item goes: how many, how much gold, destroy or not.

use eden_client::agent_text::names;
use eden_client::inventory::ItemOrder;
use eden_client::inventory::naming;
use eden_client::inventory::tools;
use eden_client::inventory::trade::TradeItem;
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::{StringKey, StringService};
use eden_ui::game::Tree;
use eden_ui::game::inventory::confirm::DestroyConfirm;
use eden_ui::game::inventory::gold::GoldSplit;
use eden_ui::game::inventory::storage;
use eden_ui::game::inventory::trade;
use eden_ui::game::item_split::QuantityBox;

use super::{InventoryHost, Transfer};

/// The trash's prompt, `%str1%` the item's name.
const DESTROY_PROMPT: u32 = eden_ui::game::inventory::confirm::text::PROMPT;

/// A quantity prompt after an inventory change: its item's count now, or
/// closed when the item left its inventory.
fn follow_prompt(
    prompt: &mut Option<QuantityBox>,
    tree: &mut Tree,
    count: impl Fn(u32) -> Option<u16>,
) {
    if let Some(mut b) = prompt.take() {
        if let Some(c) = count(b.model.item) {
            b.follow_count(tree, c);
            *prompt = Some(b);
        } else {
            b.close(tree);
        }
    }
}

impl InventoryHost {
    /// The open prompts' item names, composed once each (the string service
    /// is the frame's, not the notify's): the ground drop's confirm
    /// (text `0x457` or `0x458`) and the trash's (`0x319`), each with the
    /// item's coded name.
    pub fn name_prompts(&mut self, tree: &mut Tree, service: &mut StringService) {
        // The PvP Equipment window's composed names.
        self.pvp.compose_names(tree, service);
        // The Salvage All prompt's names; its running form ends with the job.
        self.sync_salvage_prompt(tree);
        self.name_salvage_prompt(tree, service);
        // The shown inventory's equipped items.
        if self.pvp.is_open() {
            let store = &self.store;
            let items: Vec<(u32, u32, &eden_client::inventory::Item)> = self
                .pvp
                .inventory()
                .and_then(|i| store.equipped_in(i))
                .map_or_default(|slots| {
                    (0u32..)
                        .zip(slots)
                        .filter_map(|(slot, id)| {
                            let id = (*id)?;
                            Some((slot, id, store.item(id)?))
                        })
                        .collect()
                });
            self.pvp.set_equipped(tree, service, &items);
        }
        if let Some((item, text)) = self.ground.unnamed_confirm() {
            let handle = self
                .item_name(item, naming::flag::NONE)
                .and_then(|name| names::naming(text, &name, None))
                .map(|wire| service.submit_wire(wire));
            self.ground.name_confirm(tree, handle);
        }
        if self.confirm_named.is_none()
            && let Some(confirm) = self.confirm.as_ref()
        {
            let handle = self
                .item_name(confirm.item, naming::flag::ALL)
                .and_then(|name| names::naming(DESTROY_PROMPT, &name, None))
                .map(|wire| service.submit_wire(wire));
            if let Some(h) = handle {
                confirm.set_prompt(tree, StringKey::Wire(h));
            }
            self.confirm_named = Some(handle);
        }
    }

    /// Closes the trash's prompt; its name goes back to the service.
    pub(super) fn close_confirm(&mut self, tree: &mut Tree) {
        if let Some(confirm) = self.confirm.take() {
            confirm.close(tree);
        }
        if let Some(Some(h)) = self.confirm_named.take() {
            self.stale_wires.push(h);
        }
    }

    /// An inventory item dropped on my trade cart: offer it whole, at most
    /// 255 (the order's one-byte quantity).
    pub(super) fn offer(&mut self, tree: &mut Tree, item: u32) {
        // A stack of 2 or more asks how many first.
        let count = self.store.item(item).map_or(1, |i| i.quantity.max(1));
        if count < 2 {
            self.offer_quantity(item, 1);
            return;
        }
        // `trade_whole_stacks`: the prompt's Max and OK pressed
        // for it, unless Shift is held.
        if self.offers_whole_stack() {
            self.offer_quantity(item, count.min(eden_client::item_drop::MAX_QUANTITY));
            return;
        }
        if let Some(old) = self.offer_split.take() {
            old.close(tree);
        }
        let max = count.min(eden_client::item_drop::MAX_QUANTITY);
        self.offer_split = Some(QuantityBox::open_with(
            tree,
            item,
            max,
            trade::text::OFFER_OK,
            trade::text::OFFER_PROMPT,
        ));
    }

    /// The quantity prompts (the ground drop's, the trade offer's, the
    /// move's) after an inventory change: the item's count is read again, and
    /// the box closes when the item left its inventory.
    pub(super) fn follow_split_prompts(&mut self, tree: &mut Tree) {
        // A trade item moved to the bags is offered.
        self.follow_trade_move(tree);
        let store = &self.store;
        // A stack of material storage may be larger than a carried one.
        let stack = |item: u32| {
            store.inventory_of(item)?;
            store.item(item).map(|i| i.quantity.max(1))
        };
        let count = |item| stack(item).map(|c| c.min(eden_client::item_drop::MAX_QUANTITY));
        self.ground.follow_quantity(tree, count);
        follow_prompt(&mut self.offer_split, tree, count);
        follow_prompt(&mut self.storage_click.split, tree, stack);
    }

    /// The trade offer item `(item, quantity)`.
    pub(super) fn offer_quantity(&mut self, item: u32, quantity: u16) {
        let quantity = u8::try_from(quantity.max(1)).unwrap_or(u8::MAX);
        self.store
            .trade_mut()
            .offer_item(TradeItem { item, quantity });
    }

    /// The deposit / withdraw prompts: with a maximum of 1 the gold moves at
    /// once, else the amount prompt opens (nothing without the forms).
    pub(super) fn gold_prompt(&mut self, tree: &mut Tree, forms: Option<&UiForms>, way: Transfer) {
        let (max, prompt, ok) = match way {
            Transfer::Deposit => (
                self.store.max_deposit(),
                storage::text::DEPOSIT_PROMPT,
                storage::text::DEPOSIT_OK,
            ),
            Transfer::Withdraw => (
                self.store.max_withdraw(),
                storage::text::WITHDRAW_PROMPT,
                storage::text::WITHDRAW_OK,
            ),
        };
        match max {
            0 => {}
            1 => self.transfer(way, 1),
            _ => {
                if let Some((old, _)) = self.split.take() {
                    old.close(tree);
                }
                self.split = forms
                    .and_then(|f| GoldSplit::open(tree, f, prompt, ok, max))
                    .map(|s| (s, way));
            }
        }
    }

    /// The gold transfer order with the totals after moving `amount`.
    pub(super) fn transfer(&mut self, way: Transfer, amount: u32) {
        let (gold, account) = self.store.gold();
        let (character, storage) = match way {
            Transfer::Deposit => (gold.saturating_sub(amount), account.saturating_add(amount)),
            Transfer::Withdraw => (gold.saturating_add(amount), account.saturating_sub(amount)),
        };
        self.commands
            .push(ItemOrder::TransferGold { character, storage });
    }

    /// The trash's prompt for `item`, if it may go.
    pub(super) fn ask_destroy(&mut self, tree: &mut Tree, item: u32) {
        if tools::is_destroyable(&self.store, item) && self.confirm.is_none() {
            self.confirm = Some(DestroyConfirm::open(tree, item));
        }
    }
}
