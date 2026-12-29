//! The upgrade session and its window (`eden_client::upgrade`,
//! `eden_ui::game::upgrade`): a component
//! dropped on an item (`eden_feeds::inventory_feed`'s tool drag) sends `128`;
//! `362` is answered with `127`; `361` opens the window; Upgrade sends `130`,
//! Cancel or the close box `129`; `363` closes it and sends nothing. **Real
//! sends** on the item path, one tracing line each.
//!
//! Eden-original glue; the rules are `eden_client::upgrade`'s.

use eden_client::inventory::ItemOrder;
use eden_client::inventory::naming::{self, ItemTables};
use eden_client::ui_art::ItemDye;
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_client::upgrade::{UpgradeOpen, UpgradeSession};
use eden_feeds::wire_release::release_all;
use eden_link::game::ItemMessage;
use eden_ui::game::upgrade::{UpgradeNotify, UpgradeView, UpgradeWindow, text};
use eden_ui::game::{Notify, Resources, Tree};

use eden_feeds::inventory_feed::InventoryHost;

/// The prompt's component name (the item's coded name `(component, 1)`).
const COMPONENT_NAME_FLAGS: u32 = 0x1;
/// The target's and `b`'s names (the item's coded name `(item, 0x41)`).
const ITEM_NAME_FLAGS: u32 = 0x41;
/// `b`'s description (the item's coded description `(b, 0x45)`).
const DESCRIPTION_FLAGS: u32 = 0x45;

/// The session's window.
#[derive(Debug, Default)]
pub(crate) struct UpgradeHost {
    session: UpgradeSession,
    /// A `361` not yet opened.
    pending: Option<UpgradeOpen>,
    /// A `363` arrived: the window goes.
    cancelled: bool,
    window: Option<UpgradeWindow>,
    handles: Vec<WireHandle>,
    orders: Vec<ItemOrder>,
}

impl UpgradeHost {
    /// Another instance: the session was the last one's; the window goes at
    /// the next frame and sends nothing.
    pub(crate) fn new_instance(&mut self) {
        self.session = UpgradeSession::default();
        self.pending = None;
        self.orders.clear();
        self.cancelled = true;
    }

    /// One item-feed message.
    pub(crate) fn pump(&mut self, m: &ItemMessage) {
        match *m {
            ItemMessage::UpgradeBegin { b, .. } => {
                if let Some(c) = self.session.on_begin(b) {
                    tracing::info!(?c, preview = b, "upgrade: 362, CtoS 127 sent");
                    self.orders.push(ItemOrder::Game(c));
                }
            }
            ItemMessage::UpgradeAdd { .. } => {
                self.pending = self.session.on_add();
                tracing::info!(open = ?self.pending, "upgrade: 361");
            }
            ItemMessage::UpgradeCancel => {
                self.pending = None;
                self.cancelled = self.session.on_cancel() || self.window.is_some();
            }
            _ => {}
        }
    }

    /// Orders the inventory's drops, closes or opens the window.
    pub(crate) fn frame(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        inventory: &mut InventoryHost,
        tables: &dyn ItemTables,
    ) {
        for (apply, inv) in inventory.take_upgrade_drops() {
            let c = self.session.order(apply, inv);
            tracing::info!(?c, "upgrade: component dropped, CtoS 128 sent");
            self.orders.push(ItemOrder::Game(c));
        }
        if std::mem::take(&mut self.cancelled) {
            self.close_window(tree);
        }
        if let Some(open) = self.pending.take() {
            self.open_window(tree, service, inventory, tables, open);
        }
    }

    fn open_window(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        inventory: &InventoryHost,
        tables: &dyn ItemTables,
        open: UpgradeOpen,
    ) {
        self.close_window(tree);
        let mut submit = |w: Option<eden_client::ui_strings::WireText>,
                          service: &mut StringService| {
            w.map_or(StringKey::Id(0), |w| {
                let h = service.submit_wire(w);
                self.handles.push(h);
                StringKey::Wire(h)
            })
        };
        // Text `0xcca7` with the component name as param 10 and the target name as 11.
        let component = inventory.item_name(open.component, COMPONENT_NAME_FLAGS);
        let target = inventory.item_name(open.target, ITEM_NAME_FLAGS);
        let prompt = component
            .zip(target)
            .and_then(|(c, t)| eden_client::agent_text::names::naming_two(text::PROMPT, &c, &t));
        let prompt = match prompt {
            Some(w) => submit(Some(w), service),
            None => StringKey::Id(text::PROMPT),
        };
        let name = submit(inventory.item_name(open.preview, ITEM_NAME_FLAGS), service);
        let preview = inventory.item(open.preview);
        let description = submit(
            preview.and_then(|it| naming::coded_description(it, DESCRIPTION_FLAGS, 0, 0, tables)),
            service,
        );
        let icon = preview.map(|it| {
            (
                it.data.file_id,
                ItemDye {
                    flags: it.data.flags,
                    color: it.data.color,
                    material: it.data.material,
                },
            )
        });
        tracing::info!(
            ?open,
            known = preview.is_some(),
            "upgrade: the window opens"
        );
        self.window = Some(UpgradeWindow::open(
            tree,
            UpgradeView {
                prompt,
                name,
                description,
                icon,
            },
        ));
    }

    fn close_window(&mut self, tree: &mut Tree) {
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
    }

    /// The window's texts measured (`HudHost::measured_frame`).
    pub(crate) fn layout(&mut self, tree: &mut Tree, res: &mut Resources) {
        if let Some(w) = self.window.as_mut() {
            w.layout(tree, res);
        }
    }

    /// A notify for the window. `true` when taken.
    pub(crate) fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(w) = self.window.as_ref() else {
            return false;
        };
        let sent = match w.notify(n) {
            UpgradeNotify::Pass(_) => return false,
            UpgradeNotify::Upgrade => self.session.upgrade(),
            UpgradeNotify::Close => self.session.close(),
        };
        if let Some(c) = sent {
            tracing::info!(?c, "upgrade: the window answered, sent");
            self.orders.push(ItemOrder::Game(c));
        }
        self.close_window(tree);
        true
    }

    /// The orders since the last call.
    pub(crate) fn take_orders(&mut self) -> Vec<ItemOrder> {
        std::mem::take(&mut self.orders)
    }

    /// Gives a closed window's texts back.
    pub(crate) fn release(&mut self, service: &mut StringService) {
        if self.window.is_none() {
            release_all(service, self.handles.drain(..));
        }
    }
}

#[cfg(test)]
mod tests {
    use eden_client::game_order::GameOrder;
    use eden_client::inventory::use_tool::{ComponentApply, UPGRADE_SOUND, upgrade_slot};

    use super::*;
    use crate::world_ui::test_support::stepped_1280x800 as tree;

    const TARGET: u32 = 7;
    const COMPONENT: u32 = 9;
    const PREVIEW: u32 = 0x55;

    /// A host with the window open after `128` → `362` → `361`.
    fn opened(tree: &mut Tree, service: &mut StringService) -> UpgradeHost {
        let mut host = UpgradeHost::default();
        let mut inventory = InventoryHost::default();
        host.session.order(
            ComponentApply {
                target: TARGET,
                component: COMPONENT,
                slot: upgrade_slot::PREFIX,
                sound: UPGRADE_SOUND,
            },
            1,
        );
        host.pump(&ItemMessage::UpgradeBegin {
            a: 0,
            b: PREVIEW,
            words: vec![],
        });
        assert_eq!(
            host.take_orders(),
            [ItemOrder::Game(GameOrder::UpgradeAdd {
                slot: upgrade_slot::PREFIX,
                component: COMPONENT
            })]
        );
        host.pump(&ItemMessage::UpgradeAdd { a: 0, b: 0 });
        host.frame(tree, service, &mut inventory, &naming::NoTables);
        assert!(host.window.is_some());
        host
    }

    /// Another instance: the window goes and sends nothing, and a late `361`
    /// opens none.
    #[test]
    fn a_new_instance_closes_the_window_unsent() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut host = opened(&mut tree, &mut service);
        host.new_instance();
        host.pump(&ItemMessage::UpgradeAdd { a: 0, b: 0 });
        let mut inventory = InventoryHost::default();
        host.frame(&mut tree, &mut service, &mut inventory, &naming::NoTables);
        assert!(host.window.is_none());
        assert_eq!(host.take_orders(), []);
    }

    /// Cancel sends `129`; Upgrade sends `130` and no `129`; each closes.
    #[test]
    fn the_buttons_send_their_answer() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut host = opened(&mut tree, &mut service);
        let cancel = host.window.as_ref().map(UpgradeWindow::cancel_button);
        assert!(host.on_notify(&mut tree, Notify::Activated(cancel.expect("open"))));
        assert_eq!(
            host.take_orders(),
            [ItemOrder::Game(GameOrder::UpgradeCancel)]
        );
        assert!(host.window.is_none());

        let mut host = opened(&mut tree, &mut service);
        let upgrade = host.window.as_ref().map(UpgradeWindow::upgrade_button);
        assert!(host.on_notify(&mut tree, Notify::Activated(upgrade.expect("open"))));
        assert_eq!(host.take_orders(), [ItemOrder::Game(GameOrder::UpgradeEnd)]);
        assert!(host.window.is_none());
    }

    /// Escape closes the window as the close box does (the frame's close):
    /// `129` once.
    #[test]
    fn escape_sends_the_cancel() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut host = opened(&mut tree, &mut service);
        let escape = eden_ui::game::KeyEvent {
            key: eden_ui::game::UiKey::Escape,
            pressed: true,
            repeat: false,
            mods: eden_ui::game::Modifiers::default(),
        };
        let notifies = tree.key(escape).notifies;
        assert_eq!(notifies.len(), 1);
        for n in notifies {
            assert!(host.on_notify(&mut tree, n));
        }
        assert_eq!(
            host.take_orders(),
            [ItemOrder::Game(GameOrder::UpgradeCancel)]
        );
        assert!(host.window.is_none());
    }

    /// `363` closes the window and sends nothing.
    #[test]
    fn a_server_cancel_closes_silently() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut host = opened(&mut tree, &mut service);
        host.pump(&ItemMessage::UpgradeCancel);
        host.frame(
            &mut tree,
            &mut service,
            &mut InventoryHost::default(),
            &naming::NoTables,
        );
        assert!(host.window.is_none());
        assert_eq!(host.take_orders(), Vec::<ItemOrder>::new());
    }
}
