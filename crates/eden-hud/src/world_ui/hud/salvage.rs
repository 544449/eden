//! The salvage window (`eden_client::salvage`, `eden_ui::game::salvage`): a
//! `355 SalvageBegin` routed as the client does, the window's choices sent as the
//! client sends them: `123` remove an upgrade, `122` materials, `120` cancel. **Real
//! sends** on the item path, one tracing line each.
//!
//! A `355` from Eden's Salvage All job (`eden_feeds::inventory_feed`) is the
//! job's, not the window's ([`SalvageHost::frame`]'s `job_active`).
//! The kit is the last one applied by hand (`eden_feeds::inventory_feed`'s tool
//! drag). Assumed: without one the routing takes a non-basic kit.
//!
//! The game view's part: `358` / `359` answer `CtoS 121` whoever
//! started the session; `356` closes the window (the salvage cancel); the
//! route's confirm boxes (texts `0x7b82`, `0xac92`) and the window's own
//! (`0xac91`) are `dlg_msg::MsgBox`es with yes and no (assumed: Escape counts
//! as no).
//!
//! Eden-original glue; the rules are `eden_client::salvage`'s.

use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_client::salvage::{self, SalvageClick, SalvageRoute};
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_feeds::wire_release::release_all;
use eden_link::game::ItemMessage;
use eden_ui::game::dlg_msg::{MsgBox, SLOT_NO, SLOT_YES};
use eden_ui::game::salvage::{SalvageNotify, SalvageView, SalvageWindow, text};
use eden_ui::game::{Notify, Tree};

use eden_feeds::inventory_feed::InventoryHost;

/// The tool value Eden assumes for an unknown kit (module docs).
const TOOL_UNKNOWN: u32 = eden_client::inventory::use_tool::TOOL_NONE;

/// The open window's facts.
#[derive(Debug)]
struct Open {
    window: SalvageWindow,
    /// The rows' selection values: upgrade slots 0–2, then
    /// [`salvage::SELECTION_MATERIALS`].
    choices: Vec<u32>,
    selected: Option<usize>,
    upgrades_present: bool,
    count: u32,
    prompt: StringKey,
    rows: Vec<StringKey>,
    enabled: bool,
}

impl Open {
    /// The window's view.
    fn view(&self) -> SalvageView {
        SalvageView {
            prompt: self.prompt,
            rows: self.rows.clone(),
            selected: self.selected,
            enabled: self.enabled,
        }
    }
}

/// The confirm boxes' identity on the tree.
const CONFIRM_NAME: &str = "SalvageConfirm";

/// Which confirm is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    /// A route's (`0x7b82` / `0xac92`), by its text.
    Route(u32),
    /// The window's own (`0xac91`).
    Discard,
}

/// The session's window.
#[derive(Debug, Default)]
pub(crate) struct SalvageHost {
    /// A `355` not yet routed: the item and its upgrade slots.
    begun: Option<(u32, Vec<u32>)>,
    open: Option<Open>,
    /// The open confirm box.
    confirm: Option<(MsgBox, Ask)>,
    /// A `356` arrived: the window and its box go (the salvage cancel).
    cancelled: bool,
    handles: Vec<WireHandle>,
    orders: Vec<ItemOrder>,
    /// Chat lines (comm messages `(7, …)`), string ids.
    notices: Vec<u32>,
}

impl SalvageHost {
    /// Another instance: the session was the last one's; the window and its
    /// box go at the next frame and send nothing.
    pub(crate) fn new_instance(&mut self) {
        self.begun = None;
        self.orders.clear();
        self.cancelled = true;
    }

    /// One item-feed message.
    pub(crate) fn pump(&mut self, m: &ItemMessage) {
        match m {
            ItemMessage::SalvageBegin { item, options, .. } => {
                self.begun = Some((*item, options.clone()));
            }
            ItemMessage::SalvageCancel => {
                self.begun = None;
                self.cancelled = true;
            }
            ItemMessage::SalvageEnd => self.begun = None,
            // The game view ends the session.
            ItemMessage::SalvageMaterial | ItemMessage::SalvageRemove { .. } => {
                self.begun = None;
                tracing::info!("salvage: CtoS 121 SalvageEnd sent");
                self.orders.push(ItemOrder::SalvageEnd);
            }
            _ => {}
        }
    }

    /// Routes a waiting `355` and keeps the window.
    pub(crate) fn frame(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        inventory: &InventoryHost,
        job_active: bool,
    ) {
        if std::mem::take(&mut self.cancelled) {
            self.close_all(tree);
        }
        let Some((item, options)) = self.begun.take() else {
            return;
        };
        if job_active {
            return;
        }
        let Some(data) = inventory.item(item) else {
            return;
        };
        let formula = eden_client::inventory::use_tool::formula(data);
        let tool = inventory
            .salvage_kit()
            .and_then(|kit| inventory.item(kit))
            .map_or(TOOL_UNKNOWN, eden_client::inventory::use_tool::tool);
        match salvage::route(data.data.flags, formula, tool) {
            SalvageRoute::Nothing => {
                tracing::info!(item, "salvage: nothing to salvage, CtoS 120 sent");
                self.notices.push(salvage::text::NOTHING);
                self.orders.push(ItemOrder::SalvageCancel);
            }
            SalvageRoute::Materials => {
                tracing::info!(item, "salvage: CtoS 122 SalvageMaterial sent");
                self.orders.push(ItemOrder::SalvageMaterial);
            }
            SalvageRoute::Confirm(template) => {
                // The text with the item's coded name.
                let body = inventory
                    .item_name(item, eden_client::inventory::naming::flag::ALL)
                    .and_then(|w| eden_client::agent_text::names::naming(template, &w, None))
                    .map_or(StringKey::Id(template), |w| {
                        let h = service.submit_wire(w);
                        self.handles.push(h);
                        StringKey::Wire(h)
                    });
                tracing::info!(item, template, "salvage: confirm opens");
                self.ask(tree, body, Ask::Route(template));
            }
            SalvageRoute::Window => {
                self.open_window(tree, service, inventory, item, &options);
            }
        }
    }

    /// Opens a confirm box (yes [`salvage::CONFIRM_YES`], no
    /// [`salvage::CONFIRM_NO`]), replacing an open one.
    fn ask(&mut self, tree: &mut Tree, body: StringKey, ask: Ask) {
        if let Some((b, _)) = self.confirm.take() {
            b.close(tree);
        }
        let buttons = [
            (SLOT_YES, salvage::CONFIRM_YES),
            (SLOT_NO, salvage::CONFIRM_NO),
        ];
        self.confirm = Some((MsgBox::open(tree, CONFIRM_NAME, body, &buttons), ask));
    }

    /// The window and its box go.
    fn close_all(&mut self, tree: &mut Tree) {
        if let Some((b, _)) = self.confirm.take() {
            b.close(tree);
        }
        if let Some(o) = self.open.take() {
            o.window.close(tree);
        }
    }

    /// A notify for the open confirm box: its answer, the window after it.
    fn on_confirm(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some((b, ask)) = self.confirm.as_ref() else {
            return false;
        };
        if !b.owns(n) {
            return false;
        }
        let ask = *ask;
        let yes = b.pressed(n) == Some(SLOT_YES);
        if let Some((b, _)) = self.confirm.take() {
            b.close(tree);
        }
        match ask {
            Ask::Route(template) => {
                let c = salvage::confirm_answer(template, yes);
                tracing::info!(?c, yes, "salvage: confirm answered, sent");
                self.orders.push(c);
            }
            Ask::Discard => match salvage::discard_answer(yes) {
                Some(c) => {
                    tracing::info!("salvage: CtoS 122 SalvageMaterial sent (confirmed)");
                    self.orders.push(c);
                    if let Some(o) = self.open.take() {
                        o.window.close(tree);
                    }
                }
                None => {
                    if let Some(o) = self.open.as_mut() {
                        o.enabled = true;
                        let view = o.view();
                        o.window.update(tree, &view);
                    }
                }
            },
        }
        true
    }

    fn open_window(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        inventory: &InventoryHost,
        item: u32,
        options: &[u32],
    ) {
        if let Some(o) = self.open.take() {
            o.window.close(tree);
        }
        let mut name = |id: u32, service: &mut StringService| {
            inventory
                .item_name(id, eden_client::inventory::naming::flag::ALL)
                .map_or(StringKey::Id(0), |w| {
                    let h = service.submit_wire(w);
                    self.handles.push(h);
                    StringKey::Wire(h)
                })
        };
        let mut choices = Vec::new();
        let mut rows = Vec::new();
        for (slot, &u) in (0u32..).zip(options) {
            if u != 0 {
                choices.push(slot);
                rows.push(name(u, service));
            }
        }
        let upgrades_present = !choices.is_empty();
        choices.push(salvage::SELECTION_MATERIALS);
        rows.push(name(item, service));
        let count = inventory.item(item).map_or(1, |i| u32::from(i.quantity));
        let template = if count > 1 {
            text::PROMPT_STACK
        } else if upgrades_present {
            text::PROMPT_UPGRADES
        } else {
            text::PROMPT_PLAIN
        };
        // The text with the item's coded name as param 10.
        let prompt = inventory
            .item_name(item, eden_client::inventory::naming::flag::ALL)
            .and_then(|w| eden_client::agent_text::names::naming(template, &w, None))
            .map_or(StringKey::Id(template), |w| {
                let h = service.submit_wire(w);
                self.handles.push(h);
                StringKey::Wire(h)
            });
        let view = SalvageView {
            prompt,
            rows: rows.clone(),
            selected: Some(0),
            enabled: true,
        };
        self.open = Some(Open {
            window: SalvageWindow::open(tree, &view),
            choices,
            selected: Some(0),
            upgrades_present,
            count,
            prompt,
            rows,
            enabled: true,
        });
    }

    /// A notify for the window. `true` when taken.
    pub(crate) fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        if self.on_confirm(tree, n) {
            return true;
        }
        let Some(o) = self.open.as_mut() else {
            return false;
        };
        let close = match o.window.notify(tree, n) {
            SalvageNotify::Pass(_) => return false,
            SalvageNotify::Row(r) => {
                o.selected = Some(r);
                false
            }
            SalvageNotify::Cancel => {
                tracing::info!("salvage: CtoS 120 SalvageCancel sent");
                self.orders.push(ItemOrder::SalvageCancel);
                true
            }
            SalvageNotify::Salvage => {
                let selection = o.selected.and_then(|s| o.choices.get(s)).copied();
                match selection.map(|s| salvage::salvage_click(s, o.upgrades_present, o.count)) {
                    Some(SalvageClick::Remove(slot)) => {
                        tracing::info!(slot, "salvage: CtoS 123 SalvageRemove sent");
                        self.orders
                            .push(ItemOrder::Game(GameOrder::SalvageRemove { slot }));
                        true
                    }
                    Some(SalvageClick::Materials { stays }) => {
                        tracing::info!("salvage: CtoS 122 SalvageMaterial sent");
                        self.orders.push(ItemOrder::SalvageMaterial);
                        !stays
                    }
                    Some(SalvageClick::ConfirmMaterials) => {
                        // The window is disabled until the answer.
                        o.enabled = false;
                        let view = o.view();
                        o.window.update(tree, &view);
                        self.ask(
                            tree,
                            StringKey::Id(salvage::text::DISCARD_UPGRADES),
                            Ask::Discard,
                        );
                        return true;
                    }
                    None => false,
                }
            }
        };
        if close {
            if let Some(o) = self.open.take() {
                o.window.close(tree);
            }
        } else {
            let view = o.view();
            o.window.update(tree, &view);
        }
        true
    }

    /// The orders since the last call.
    pub(crate) fn take_orders(&mut self) -> Vec<ItemOrder> {
        std::mem::take(&mut self.orders)
    }

    /// The chat notices since the last call (string ids, channel 7).
    pub(crate) fn take_notices(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.notices)
    }

    /// Gives a closed window's texts back.
    pub(crate) fn release(&mut self, service: &mut StringService) {
        if self.open.is_none() && self.confirm.is_none() {
            release_all(service, self.handles.drain(..));
        }
    }
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::world_ui::test_support::stepped_1280x800 as tree;

    /// The game view: `358` and `359` answer `CtoS 121`; `357` and `356` do
    /// not.
    #[test]
    fn the_game_view_ends_the_session_on_materials_and_removal() {
        let mut host = SalvageHost::default();
        host.pump(&ItemMessage::SalvageMaterial);
        host.pump(&ItemMessage::SalvageRemove { slot: 1 });
        host.pump(&ItemMessage::SalvageEnd);
        host.pump(&ItemMessage::SalvageCancel);
        assert_eq!(
            host.take_orders(),
            [ItemOrder::SalvageEnd, ItemOrder::SalvageEnd]
        );
    }

    /// The route confirms: the kit confirm's yes ends the session, no
    /// cancels; a `356` closes an open box.
    #[test]
    fn a_route_confirm_answers_and_a_cancel_closes_it() {
        let mut tree = tree();
        let mut host = SalvageHost::default();
        for (slot, sent) in [
            (SLOT_YES, ItemOrder::SalvageEnd),
            (SLOT_NO, ItemOrder::SalvageCancel),
        ] {
            host.ask(
                &mut tree,
                StringKey::Id(salvage::text::KIT_CONFIRM),
                Ask::Route(salvage::text::KIT_CONFIRM),
            );
            let button = tree
                .find_child_by_name(tree.root(), CONFIRM_NAME)
                .and_then(|w| tree.child(w, slot))
                .expect("the box's button");
            assert!(host.on_notify(&mut tree, Notify::Activated(button)));
            assert_eq!(host.take_orders(), [sent]);
            assert!(host.confirm.is_none());
        }
        host.ask(
            &mut tree,
            StringKey::Id(salvage::text::BASIC_CONFIRM),
            Ask::Route(salvage::text::BASIC_CONFIRM),
        );
        host.pump(&ItemMessage::SalvageCancel);
        assert!(std::mem::take(&mut host.cancelled));
        host.close_all(&mut tree);
        assert!(host.confirm.is_none());
    }
}
