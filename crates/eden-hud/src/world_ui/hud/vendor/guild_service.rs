//! The guild lord's Add Service page (`eden_client::vendor::guild_service`,
//! `eden_ui::game::vendor::guild_service`): `200 ServiceGuildAddService`
//! opens it, Add sends `CtoS 52` (a **real send**, one tracing line, as the
//! merchant's), `204` / `198` for service 5 answer it.
//!
//! Eden-original glue; the rules are `eden_client::vendor::guild_service`'s.

use eden_client::game_order::GameOrder;
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;
use eden_client::vendor::guild_service::{self as gs, AddServicePage};
use eden_ui::game::vendor::guild_service::{
    GuildServiceNotify, GuildServiceView, GuildServiceWindow, ServiceView,
};
use eden_ui::game::{Notify, Resources, Tree};

/// The page and its window.
#[derive(Debug, Default)]
pub(super) struct GuildServiceHost {
    page: Option<AddServicePage>,
    window: Option<GuildServiceWindow>,
    /// A service error for the next frame's box.
    pending_error: Option<u32>,
    dirty: bool,
    orders: Vec<GameOrder>,
    /// The character's gold at the last frame (the gold).
    gold: u32,
}

impl GuildServiceHost {
    /// `200`: a page for the `offered` and `owned` masks (a new session's
    /// window replaces the old).
    pub(super) fn open(&mut self, offered: u32, owned: u32) {
        tracing::info!(offered, owned, "guild add-service page (StoC 200)");
        self.page = Some(AddServicePage::new(offered, owned));
        self.pending_error = None;
        self.dirty = true;
    }

    /// Whether the page is up (tests).
    #[cfg(test)]
    pub(super) const fn is_open(&self) -> bool {
        self.page.is_some()
    }

    /// The page goes (a merchant session, world input, a new instance);
    /// the window with the next frame.
    pub(super) fn drop_page(&mut self) {
        self.page = None;
        self.dirty = true;
    }

    /// `204` for service 5: the pending service is owned.
    pub(super) fn on_success(&mut self) {
        if let Some(service) = self.page.as_mut().and_then(AddServicePage::on_success) {
            // `Pending:` the chat line, text `0x72a` with the name as param 10.
            tracing::info!(service, "guild add-service: StoC 204 ServiceSuccess");
            self.dirty = true;
        }
    }

    /// `198` for service 5: the box, while an Add was pending.
    pub(super) fn on_error(&mut self, error: u32) {
        if self.page.as_mut().is_some_and(AddServicePage::on_error) {
            tracing::warn!(error, "guild add-service: StoC 198 ServiceError");
            self.pending_error = Some(eden_client::vendor::error_text(gs::SERVICE, error));
            self.dirty = true;
        }
    }

    /// The window follows the page; `title` is the NPC's name, `gold` the
    /// character's.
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
        if !std::mem::take(&mut self.dirty) && self.window.is_some() {
            // Only Add follows the gold.
            if let Some(w) = self.window.as_ref() {
                tree.set_enabled(w.add_button(), page.add_enabled(gold));
            }
            return;
        }
        let services = page.services();
        let rows: Vec<ServiceView> = services
            .iter()
            .map(|&s| ServiceView {
                name: StringKey::Id(gs::name(s).unwrap_or(0)),
                cell: gs::icon_cell(s),
                cost: gs::cost(s).unwrap_or(0),
                owned: page.owns(s),
            })
            .collect();
        let selected = page
            .selected()
            .and_then(|s| services.iter().position(|&x| x == s));
        let view = GuildServiceView {
            title,
            rows,
            selected,
            description: page.selected().and_then(gs::description).map(StringKey::Id),
            add_enabled: page.add_enabled(gold),
        };
        match self.window.as_mut() {
            Some(w) => w.update(tree, &view),
            None => self.window = Some(GuildServiceWindow::open(tree, forms, &view)),
        }
        if let (Some(w), Some(text)) = (self.window.as_mut(), self.pending_error.take()) {
            w.show_error(tree, text);
        }
    }

    /// The open window measures its help (`GuildServiceWindow::measure`).
    pub(super) fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        if let Some(w) = self.window.as_mut() {
            w.measure(tree, res);
        }
    }

    /// A notify for the window; `true` when taken.
    pub(super) fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let gold = self.gold;
        let Some(w) = self.window.as_mut() else {
            return false;
        };
        match w.notify(tree, n) {
            GuildServiceNotify::Pass(_) => return false,
            GuildServiceNotify::Consumed => {}
            GuildServiceNotify::Row(row) => {
                if let Some(page) = self.page.as_mut()
                    && let Some(&s) = page.services().get(row)
                {
                    page.select(s);
                }
            }
            GuildServiceNotify::Add => {
                if let Some(order) = self.page.as_mut().and_then(|p| p.add(gold)) {
                    tracing::info!(
                        service = order.service,
                        cost = order.cost,
                        "guild add-service: CtoS 52 OrderGuildAddService sent"
                    );
                    self.orders.push(eden_client::game_order::guild_add_service(
                        order.cost,
                        order.service,
                    ));
                }
            }
            // Exit closes the page; nothing is sent.
            GuildServiceNotify::Exit => {
                self.page = None;
                if let Some(w) = self.window.take() {
                    w.close(tree);
                }
            }
        }
        self.dirty = true;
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

    /// `200` opens the window; Exit closes it and sends nothing.
    #[test]
    fn the_page_opens_on_200_and_exit_sends_nothing() {
        let mut tree = tree();
        let mut host = GuildServiceHost::default();
        host.open(0b110, 0);
        host.frame(&mut tree, None, StringKey::Id(3), 0);
        let window = host.window.as_ref().map(|w| w.window);
        assert!(window.and_then(|w| tree.rect(w)).is_some());
        let closed = window.map(Notify::CloseClicked);
        assert!(closed.is_some_and(|n| host.on_notify(&mut tree, n)));
        assert!(!host.is_open());
        assert_eq!(host.take_orders(), Vec::<GameOrder>::new());
    }
}
