//! Dropping an item to the ground: an inventory
//! item released over the world (no game frame under the point) runs
//! `eden_client::item_drop::decide`; its prompts are `eden_ui::game::item_drop`'s
//! and `eden_ui::game::item_split`'s; the order is `CtoS 44`, re-gated at send.
//! Nothing is removed locally: the item leaves the bag on `333` / `313`.
//!
//! **Eden's**: the map is the session's instance type (the viewer's explorable
//! before one is named) and there is no cinematic; the ground item draws
//! (`eden_client::agent_model::ground_item`); its `309` reservation
//! (`eden_client::item_drop::Reservations`) colours its name tag
//! ([`GroundDrop::reservation_owner`]). The reply is `333` then `32`. **Gold**: the
//! Inventory dialog's readout dragged over the world runs the gold decision and its
//! amount prompt, then the order (`CtoS 47`, sent with a log line). A **bag**
//! dragged off the bag strip runs the bag decision (the droppable-bag test, then
//! the item path's `CtoS 44`).
//!
//! Eden-original glue; the rules are `eden_client::item_drop`'s.

use std::time::Instant;

use eden_client::agent_text::filter::MissionMap;
use eden_client::inventory::ItemOrder;
use eden_client::item_drop::{
    DropDecision, DropGate, DropSource, Reservations, TradeClock, accepts, decide, may_send, text,
};
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::{StringKey, WireHandle};
use eden_ui::game::inventory::gold::{GoldSplit, SplitNotify};
use eden_ui::game::item_drop::{DropChoice, DropConfirm};
use eden_ui::game::item_split::QuantityBox;
use eden_ui::game::{Notify, Tree};

/// The open prompt.
#[derive(Debug)]
enum Prompt {
    Confirm(DropConfirm),
    Quantity(QuantityBox),
    /// The amount prompt with the drop's texts.
    Gold(GoldSplit),
}

/// The drop's state: the trade clock and the open prompt.
#[derive(Debug)]
pub(super) struct GroundDrop {
    trades: TradeClock,
    /// The loot reservations (`StoC 309`).
    reservations: Reservations,
    prompt: Option<Prompt>,
    epoch: Instant,
    /// The confirm's name: `None` until composed (the host's next frame,
    /// which holds the string service), then its wire handle if any.
    #[allow(
        clippy::option_option,
        reason = "not composed / composed without / with a handle"
    )]
    named: Option<Option<WireHandle>>,
    /// Handles of closed confirms, for the service to release.
    released: Vec<WireHandle>,
    /// The instance's type ([`Self::set_map`]).
    map: Option<MissionMap>,
}

impl Default for GroundDrop {
    fn default() -> Self {
        Self {
            trades: TradeClock::default(),
            reservations: Reservations::default(),
            prompt: None,
            epoch: Instant::now(),
            named: None,
            released: Vec::new(),
            map: None,
        }
    }
}

/// The drop gate: the instance's own type is explorable (the viewer's before
/// the session names one), and there is no cinematic.
fn gate(map: Option<MissionMap>) -> DropGate {
    DropGate {
        explorable: matches!(
            map.unwrap_or(eden_base::world_types::VIEWER_MAP),
            MissionMap::Explorable
        ),
        cinematic: false,
    }
}

impl GroundDrop {
    /// The instance's type, from the session (`WorldUi::set_name_context`).
    pub(super) const fn set_map(&mut self, map: Option<MissionMap>) {
        self.map = map;
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// Another instance: no recent trade, no reservations, no open prompt.
    pub(super) fn new_instance(&mut self, tree: &mut Tree) {
        self.trades.reset();
        self.reservations = Reservations::default();
        self.close(tree);
    }

    /// A trade closed or executed: the 60 s window starts.
    pub(super) fn trade_closed(&mut self) {
        self.trades.closed(self.now_ms());
    }

    /// `StoC 309` for a known `item`. The ended timers go first; their owner
    /// display has no agent to clear.
    pub(super) fn assign(&mut self, item: u32, owner: u16, seconds: f32) {
        let now = self.now_ms();
        for ended in self.reservations.expire(now) {
            tracing::debug!(item = ended, "loot reservation ended");
        }
        self.reservations.assign(item, owner, seconds, now);
    }

    /// `item`'s reservation owner (an agent) while it runs: the ground
    /// item's tag colour.
    pub(super) fn reservation_owner(&self, item: u32) -> Option<u16> {
        self.reservations.owner(item, self.now_ms())
    }

    /// `StoC 345 Pickup`: `item`'s reservation ends.
    pub(super) fn picked_up(&mut self, item: u32) {
        if self.reservations.picked_up(item) {
            tracing::debug!(item, "loot reservation ended by a pickup");
        }
    }

    /// `StoC 350`/`351`/`353`/`354` for `item`: a running
    /// reservation ends.
    pub(super) fn detail_reported(&mut self, item: u32) {
        if self.reservations.destroy(item) {
            tracing::debug!(item, "loot reservation ended by a re-detail");
        }
    }

    /// Whether the ground takes `source` here.
    pub(super) fn accepts(&self, source: DropSource) -> bool {
        accepts(source, gate(self.map))
    }

    /// `item` (its flags and count) released over the world; `trade_open`
    /// while a trade window is up. Orders go to `commands`.
    pub(super) fn release(
        &mut self,
        tree: &mut Tree,
        (item, flags, count): (u32, u32, u16),
        trade_open: bool,
        commands: &mut Vec<ItemOrder>,
    ) {
        self.run(
            tree,
            DropSource::Item { item, flags, count },
            trade_open,
            commands,
        );
    }

    /// A bag (`item`, holding `contents` items) released over the world.
    pub(super) fn release_bag(
        &mut self,
        tree: &mut Tree,
        (item, contents): (u32, u32),
        trade_open: bool,
        commands: &mut Vec<ItemOrder>,
    ) {
        self.run(
            tree,
            DropSource::Bag { item, contents },
            trade_open,
            commands,
        );
    }

    /// The decision tree for an item or a bag, and its prompt or order.
    pub(super) fn run(
        &mut self,
        tree: &mut Tree,
        source: DropSource,
        trade_open: bool,
        commands: &mut Vec<ItemOrder>,
    ) {
        if self.prompt.is_some() {
            return;
        }
        let gate = gate(self.map);
        match decide(source, gate, trade_open, self.trades, self.now_ms()) {
            DropDecision::AskQuantity { item, max } => {
                self.prompt = Some(Prompt::Quantity(QuantityBox::open(tree, item, max)));
            }
            DropDecision::Confirm { item, text } => {
                self.prompt = Some(Prompt::Confirm(DropConfirm::open(tree, item, text)));
            }
            d @ DropDecision::Drop { .. } => send(d, gate, commands),
            _ => {}
        }
    }

    /// The gold readout released over the world with `gold` carried: `≤ 1`
    /// drops 1 at once, else the amount prompt.
    pub(super) fn release_gold(
        &mut self,
        tree: &mut Tree,
        forms: Option<&UiForms>,
        gold: u32,
        commands: &mut Vec<ItemOrder>,
    ) {
        if self.prompt.is_some() {
            return;
        }
        let source = DropSource::Gold { gold };
        let gate = gate(self.map);
        match decide(source, gate, false, self.trades, self.now_ms()) {
            DropDecision::AskGold { max } => {
                self.prompt = forms
                    .and_then(|f| GoldSplit::open(tree, f, text::GOLD_PROMPT, text::GOLD_OK, max))
                    .map(Prompt::Gold);
            }
            d @ DropDecision::DropGold { .. } => drop_gold(d, gate, commands),
            _ => {}
        }
    }

    /// A notify for an open prompt; `true` when taken.
    pub(super) fn on_notify(
        &mut self,
        tree: &mut Tree,
        n: Notify,
        commands: &mut Vec<ItemOrder>,
    ) -> bool {
        if let Some(Prompt::Gold(split)) = self.prompt.as_ref() {
            match split.notify(tree, n) {
                SplitNotify::Pass(_) => return false,
                SplitNotify::Consumed => return true,
                SplitNotify::Ok(amount) => {
                    drop_gold(DropDecision::DropGold { amount }, gate(self.map), commands);
                }
                SplitNotify::Cancel => {}
            }
            self.close(tree);
            return true;
        }
        let (choice, item) = match self.prompt.as_mut() {
            Some(Prompt::Confirm(c)) => (c.notify(n), c.item),
            Some(Prompt::Quantity(q)) => (q.notify(tree, n), q.model.item),
            Some(Prompt::Gold(_)) | None => return false,
        };
        let Some(choice) = choice else {
            return false;
        };
        if choice == DropChoice::Consumed {
            return true;
        }
        if let DropChoice::Drop(quantity) = choice {
            send(
                DropDecision::Drop { item, quantity },
                gate(self.map),
                commands,
            );
        }
        self.close(tree);
        true
    }

    /// The open confirm's item and prompt id while its `{str1}` is unnamed.
    pub(super) fn unnamed_confirm(&self) -> Option<(u32, u32)> {
        match (&self.prompt, self.named) {
            (Some(Prompt::Confirm(c)), None) => Some((c.item, c.text)),
            _ => None,
        }
    }

    /// The confirm's prompt with the item named (its coded name in the
    /// prompt's text); `None`: no name could be
    /// composed, the prompt stays as opened.
    pub(super) fn name_confirm(&mut self, tree: &mut Tree, handle: Option<WireHandle>) {
        if let (Some(Prompt::Confirm(c)), Some(h)) = (&self.prompt, handle) {
            c.set_prompt(tree, StringKey::Wire(h));
        }
        self.named = Some(handle);
    }

    /// The quantity prompt after an inventory change, with its item's count
    /// now (`None`: the item left the inventory, and the box
    /// closes).
    pub(super) fn follow_quantity(&mut self, tree: &mut Tree, count: impl Fn(u32) -> Option<u16>) {
        let Some(Prompt::Quantity(q)) = self.prompt.as_mut() else {
            return;
        };
        match count(q.model.item) {
            Some(c) => q.follow_count(tree, c),
            None => self.close(tree),
        }
    }

    /// The wire handles of closed confirms.
    pub(super) fn take_released(&mut self) -> Vec<WireHandle> {
        std::mem::take(&mut self.released)
    }

    /// Closes an open prompt.
    pub(super) fn close(&mut self, tree: &mut Tree) {
        if let Some(Some(h)) = self.named.take() {
            self.released.push(h);
        }
        match self.prompt.take() {
            Some(Prompt::Confirm(c)) => c.close(tree),
            Some(Prompt::Quantity(q)) => q.close(tree),
            Some(Prompt::Gold(g)) => g.close(tree),
            None => {}
        }
    }
}

/// A gold drop the gate passes: `CtoS 47 OrderDropGold`,
/// logged with the amount only.
fn drop_gold(d: DropDecision, gate: DropGate, commands: &mut Vec<ItemOrder>) {
    if let DropDecision::DropGold { amount } = d
        && may_send(d, gate)
    {
        tracing::info!(amount, "gold drop (CtoS 47) sent");
        commands.push(ItemOrder::DropGold { amount });
    }
}

/// The send-time gate, then `CtoS 44`.
fn send(d: DropDecision, gate: DropGate, commands: &mut Vec<ItemOrder>) {
    if !may_send(d, gate) {
        return;
    }
    if let DropDecision::Drop { item, quantity } = d
        && let Ok(quantity) = u8::try_from(quantity)
    {
        commands.push(ItemOrder::Drop { item, quantity });
    }
}
