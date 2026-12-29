//! The Guild Registrar's page (`eden_client::vendor::guild_register`,
//! `eden_ui::game::vendor::guild_register`): `195 ServiceBasic {8, price}`
//! opens it, Accept sends `CtoS 54` (a **real send** on the player's click
//! only, one tracing line without the typed texts), `198 {8, e}` shows the
//! error box (`2`: the censored-word text), `204 {8}` closes it.
//!
//! Eden-original glue; the rules are `eden_client::vendor::guild_register`'s.

use eden_client::game_order::GameOrder;
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;
use eden_client::vendor::guild_register::RegisterPage;
use eden_ui::game::vendor::guild_register::{
    GuildRegisterNotify, GuildRegisterView, GuildRegisterWindow,
};
use eden_ui::game::{Notify, Tree};

/// The page and its window.
#[derive(Debug, Default)]
pub(super) struct GuildRegisterHost {
    page: Option<RegisterPage>,
    window: Option<GuildRegisterWindow>,
    /// A service error's text for the next frame's box.
    pending_error: Option<u32>,
    orders: Vec<GameOrder>,
    /// The character's gold at the last frame (the gold).
    gold: u32,
    /// The guild id is not 0.
    in_guild: bool,
}

impl GuildRegisterHost {
    /// `195 {8, price}`: the page (a new session's replaces the old).
    pub(super) fn open(&mut self, price: u32) {
        tracing::info!(price, "guild registrar page (StoC 195 {{8}})");
        self.page = Some(RegisterPage::new(price));
        self.pending_error = None;
    }

    /// Whether the page is up (tests).
    #[cfg(test)]
    pub(super) const fn is_open(&self) -> bool {
        self.page.is_some()
    }

    /// The page goes; the window with the next frame.
    pub(super) fn drop_page(&mut self) {
        self.page = None;
    }

    /// The guild id is not 0.
    pub(super) fn set_in_guild(&mut self, in_guild: bool) {
        self.in_guild = in_guild;
    }

    /// `204 {8}`: the guild exists; the page closes.
    pub(super) fn on_success(&mut self) {
        if self.page.as_mut().is_some_and(RegisterPage::on_success) {
            tracing::info!("guild registrar: StoC 204 ServiceSuccess");
            self.page = None;
        }
    }

    /// `198 {8, error}`: the box, while an Accept was pending.
    pub(super) fn on_error(&mut self, error: u32) {
        if let Some(text) = self.page.as_mut().and_then(|p| p.on_error(error)) {
            tracing::warn!(error, "guild registrar: StoC 198 ServiceError");
            self.pending_error = Some(text);
        }
    }

    /// The window follows the page; `title` is the NPC's name, `gold` the
    /// character's. Accept is re-evaluated every frame from the fields.
    pub(super) fn frame(
        &mut self,
        tree: &mut Tree,
        forms: Option<&UiForms>,
        title: StringKey,
        gold: u32,
    ) {
        self.gold = gold;
        let Some(page) = self.page.as_ref() else {
            if let Some(w) = self.window.take() {
                w.close(tree);
            }
            return;
        };
        let accept_enabled = self.window.as_ref().is_some_and(|w| {
            let (name, tag) = w.name_and_tag(tree);
            page.accept_enabled(gold, self.in_guild, &name, &tag)
        });
        let view = GuildRegisterView {
            title,
            price: page.price(),
            accept_enabled,
        };
        match self.window.as_ref() {
            Some(w) => w.update(tree, &view),
            None => self.window = Some(GuildRegisterWindow::open(tree, forms, &view)),
        }
        if let (Some(w), Some(text)) = (self.window.as_mut(), self.pending_error.take()) {
            w.show_error(tree, text);
        }
    }

    /// The tab's text width (each frame, after [`Self::frame`]).
    pub(super) fn measure(&mut self, tree: &mut Tree, res: &mut eden_ui::game::Resources) {
        if let Some(w) = self.window.as_mut() {
            w.measure(tree, res);
        }
    }

    /// A notify for the window; `true` when taken.
    pub(super) fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let (gold, in_guild) = (self.gold, self.in_guild);
        let Some(w) = self.window.as_mut() else {
            return false;
        };
        match w.notify(tree, n) {
            GuildRegisterNotify::Pass(_) => return false,
            GuildRegisterNotify::Consumed => {}
            GuildRegisterNotify::Accept => {
                let (name, tag) = w.name_and_tag(tree);
                if let Some(order) = self
                    .page
                    .as_mut()
                    .and_then(|p| p.accept(gold, in_guild, &name, &tag))
                {
                    tracing::info!(
                        price = order.price,
                        "guild registrar: CtoS 54 OrderGuildCreate sent"
                    );
                    self.orders.push(GameOrder::GuildCreate {
                        price: order.price,
                        name: order.name,
                        tag: order.tag,
                    });
                }
            }
            // Cancel closes the page; nothing is sent.
            GuildRegisterNotify::Cancel => {
                self.page = None;
                if let Some(w) = self.window.take() {
                    w.close(tree);
                }
            }
        }
        true
    }

    /// The orders since the last call.
    pub(super) fn take_orders(&mut self) -> Vec<GameOrder> {
        std::mem::take(&mut self.orders)
    }
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::world_ui::test_support::stepped_1280x800 as tree;
    use crate::world_ui::test_support::type_into;

    /// Synthetic texts: `195 {8, 100}` opens the page; Accept stays off until
    /// both fields are valid, then sends `CtoS 54 {100, name, tag}` once; `198
    /// {8, 2}` shows the censored-word box and frees Accept; `204 {8}` closes
    /// the page. Cancel sends nothing. Fails on an Accept sent with an invalid
    /// tag or twice, a box without a pending Accept, or the page left open
    /// after `204`.
    #[test]
    fn the_registrar_sends_54_on_accept_and_closes_on_204() {
        let mut tree = tree();
        let mut host = GuildRegisterHost::default();
        host.open(100);
        host.frame(&mut tree, None, StringKey::Id(3), 1_000);
        let (accept, name, tag) = {
            let w = host.window.as_ref().expect("the window");
            (w.accept_button(), w.name_field(), w.tag_field())
        };
        type_into(&mut tree, name, "Order Of Tests");
        type_into(&mut tree, tag, "O1");
        host.frame(&mut tree, None, StringKey::Id(3), 1_000);
        assert!(!tree.is_enabled(accept), "a tag with a digit");
        assert!(host.on_notify(&mut tree, Notify::Activated(accept)));
        assert!(host.take_orders().is_empty(), "expected none");
        if let Some(e) = tree.control_mut::<eden_ui::game::widgets::edit_box::EditBox>(tag) {
            e.clear();
        }
        type_into(&mut tree, tag, "OOT");
        host.frame(&mut tree, None, StringKey::Id(3), 1_000);
        assert!(tree.is_enabled(accept));
        assert!(host.on_notify(&mut tree, Notify::Activated(accept)));
        let orders = host.take_orders();
        let [GameOrder::GuildCreate { price, name, tag }] = orders.as_slice() else {
            panic!("one CtoS 54, got {orders:?}");
        };
        assert_eq!((*price, name.len, tag.len), (100, 14, 3));
        host.frame(&mut tree, None, StringKey::Id(3), 1_000);
        assert!(!tree.is_enabled(accept), "pending");
        host.on_error(2);
        assert_eq!(host.pending_error, Some(0x409));
        host.frame(&mut tree, None, StringKey::Id(3), 1_000);
        assert!(tree.is_enabled(accept), "the error frees Accept");
        host.on_error(2);
        assert_eq!(host.pending_error, None, "no Accept pending");
        assert!(host.on_notify(&mut tree, Notify::Activated(accept)));
        assert_eq!(host.take_orders().len(), 1);
        host.on_success();
        assert!(!host.is_open());
        host.frame(&mut tree, None, StringKey::Id(3), 1_000);
        assert!(host.window.is_none());
    }

    /// The vendor dispatch: `195 {8, 100}` opens the registrar (not the
    /// "service with no page" arm), `198 {8, 2}` and `204 {8}`
    /// reach it, and another service's page drops it. Fails when service 8 is
    /// routed nowhere.
    #[test]
    fn service_eight_reaches_the_registrar() {
        use eden_link::game::{CharacterMisc, ItemMessage, TransactionEvent};
        let mut host = super::super::VendorHost::default();
        host.pump(&ItemMessage::Service(CharacterMisc::ServiceBasic {
            transaction: 8,
            value: 100,
        }));
        assert!(host.register.is_open());
        host.pump(&ItemMessage::Service(CharacterMisc::ServiceError {
            transaction: 8,
            error: 2,
        }));
        assert!(host.register.is_open(), "an error keeps the page");
        host.pump(&ItemMessage::Service(CharacterMisc::Transaction {
            event: TransactionEvent::ServiceSuccess,
            transaction: 8,
        }));
        assert!(
            host.register.is_open(),
            "no Accept pending: 204 changes nothing"
        );
        host.pump(&ItemMessage::Service(CharacterMisc::ServiceBasic {
            transaction: 9,
            value: 1_000,
        }));
        assert!(!host.register.is_open(), "the emblemer's page replaces it");
    }

    /// A member of a guild, or a character short of the price, cannot
    /// Accept; Cancel closes without a send.
    #[test]
    fn a_member_cannot_register_and_cancel_sends_nothing() {
        let mut tree = tree();
        let mut host = GuildRegisterHost::default();
        host.set_in_guild(true);
        host.open(100);
        host.frame(&mut tree, None, StringKey::Id(3), 1_000);
        let w = host.window.as_ref().expect("the window");
        let (accept, name, tag, window) =
            (w.accept_button(), w.name_field(), w.tag_field(), w.window);
        type_into(&mut tree, name, "Order Of Tests");
        type_into(&mut tree, tag, "OOT");
        host.frame(&mut tree, None, StringKey::Id(3), 1_000);
        assert!(!tree.is_enabled(accept), "in a guild");
        host.set_in_guild(false);
        host.frame(&mut tree, None, StringKey::Id(3), 99);
        assert!(!tree.is_enabled(accept), "short of the price");
        assert!(host.on_notify(&mut tree, Notify::CloseClicked(window)));
        assert!(!host.is_open());
        assert!(host.take_orders().is_empty(), "expected none");
    }
}
