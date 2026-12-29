//! The account-name page (`eden_client::vendor::acct_name`,
//! `eden_ui::game::vendor::acct_name`): `195 ServiceBasic {0, …}` opens it,
//! the confirm's Accept Name sends `CtoS 78 OrderTransactString {0, name}`
//! (a **real send** on the player's click only, one tracing line without
//! the name), `198 {0, e}` shows the error box, `204 {0}` posts the success
//! line and closes it.
//!
//! The rows are the account's characters from the last Play's roster; the
//! account's name is `48 AcctNameData`'s.
//!
//! Eden-original glue; the rules are `eden_client::vendor::acct_name`'s.

use std::sync::Arc;

use eden_client::inventory::ItemOrder;
use eden_client::pregame::PregameCharacters;
use eden_client::ui_strings::StringKey;
use eden_client::vendor::acct_name::{self as rules, AcctNamePage};
use eden_ui::game::vendor::acct_name::{AcctNameNotify, AcctNameView, AcctNameWindow};
use eden_ui::game::{Notify, Resources, Tree};

/// The page and its window.
#[derive(Debug, Default)]
pub(super) struct AcctNameHost {
    page: Option<AcctNamePage>,
    window: Option<AcctNameWindow>,
    /// A service error's text for the next frame's box.
    pending_error: Option<u32>,
    orders: Vec<ItemOrder>,
    /// The success lines' coded units since the last take.
    lines: Vec<Vec<u16>>,
    /// The account's characters (the last Play's roster).
    roster: Option<Arc<PregameCharacters>>,
    /// The account's name (`48 AcctNameData`), if known.
    account: Option<Vec<u16>>,
}

impl AcctNameHost {
    /// `195 {0, …}`: the page (a new session's replaces the old).
    pub(super) fn open(&mut self) {
        tracing::info!("account-name page (StoC 195 {{0}})");
        self.page = Some(AcctNamePage::default());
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

    /// The roster and the account's name, each frame.
    pub(super) fn set_inputs(
        &mut self,
        roster: Option<Arc<PregameCharacters>>,
        account: Option<&[u16]>,
    ) {
        self.roster = roster;
        if self.account.as_deref() != account {
            self.account = account.map(<[u16]>::to_vec);
        }
    }

    /// `204 {0}`: the success line, then the page closes.
    pub(super) fn on_success(&mut self) {
        if let Some(line) = self.page.as_mut().and_then(AcctNamePage::on_success) {
            tracing::info!("account name: StoC 204 ServiceSuccess");
            self.lines.push(line);
            self.page = None;
        }
    }

    /// `198 {0, error}`: the box, while a name was out.
    pub(super) fn on_error(&mut self, error: u32) {
        if let Some(text) = self.page.as_mut().and_then(|p| p.on_error(error)) {
            tracing::warn!(error, "account name: StoC 198 ServiceError");
            self.pending_error = Some(text);
        }
    }

    /// The window follows the page; `title` is the NPC's name.
    pub(super) fn frame(&mut self, tree: &mut Tree, title: StringKey) {
        let (Some(page), Some(roster)) = (self.page.as_ref(), self.roster.as_ref()) else {
            if let Some(w) = self.window.take() {
                w.close(tree);
            }
            return;
        };
        let account = self.account.as_deref();
        let accept_enabled = self.window.as_ref().is_some_and(|w| {
            let chosen = w.chosen(tree).is_some();
            let is_account = account.is_some_and(|a| w.chosen_is(tree, a));
            page.accept_enabled(chosen, is_account)
        });
        let view = AcctNameView {
            title,
            accept_enabled,
        };
        if let Some(w) = self.window.as_ref() {
            w.update(tree, &view);
            w.sync_confirm(tree);
        } else {
            let cards = roster.characters();
            let order = rules::sorted(cards);
            let chosen = rules::initial(cards, &order, account);
            let w = AcctNameWindow::open(tree, &view, Arc::clone(roster), &order, chosen);
            self.window = Some(w);
        }
        if let (Some(w), Some(text)) = (self.window.as_mut(), self.pending_error.take()) {
            w.show_error(tree, text);
        }
    }

    /// Each frame with the resources (the help, the tab, the confirm).
    pub(super) fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        if let Some(w) = self.window.as_mut() {
            w.measure(tree, res);
        }
    }

    /// A notify for the window; `true` when taken.
    pub(super) fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(w) = self.window.as_mut() else {
            return false;
        };
        match w.notify(tree, n) {
            AcctNameNotify::Pass(_) => return false,
            AcctNameNotify::Consumed => {}
            AcctNameNotify::Accept => {
                let chosen = w.chosen(tree).is_some();
                let is_account = self
                    .account
                    .as_deref()
                    .is_some_and(|a| w.chosen_is(tree, a));
                if self
                    .page
                    .as_mut()
                    .is_some_and(|p| p.confirm(chosen, is_account))
                {
                    w.open_confirm(tree);
                }
            }
            AcctNameNotify::ConfirmAccept => {
                let name = w.confirmed_name(tree);
                w.close_confirm(tree);
                let order = name
                    .as_deref()
                    .and_then(|n| self.page.as_mut().and_then(|p| p.execute(n)));
                if let Some(order) = order {
                    tracing::info!("account name: CtoS 78 OrderTransactString sent");
                    self.orders.push(ItemOrder::Transact(order));
                } else if let Some(p) = self.page.as_mut() {
                    p.cancel_confirm();
                }
            }
            AcctNameNotify::ConfirmCancel => {
                w.close_confirm(tree);
                if let Some(p) = self.page.as_mut() {
                    p.cancel_confirm();
                }
            }
            // Goodbye closes the page; nothing is sent.
            AcctNameNotify::Goodbye => {
                self.page = None;
                if let Some(w) = self.window.take() {
                    w.close(tree);
                }
            }
        }
        true
    }

    /// The orders since the last call.
    pub(super) fn take_orders(&mut self) -> Vec<ItemOrder> {
        std::mem::take(&mut self.orders)
    }

    /// The success lines since the last call.
    pub(super) fn take_lines(&mut self) -> Vec<Vec<u16>> {
        std::mem::take(&mut self.lines)
    }
}

#[cfg(test)]
mod tests {
    use eden_client::vendor::acct_name::TransactOrder;

    use super::*;
    use crate::world_ui::test_support::stepped_1280x800 as tree;
    use crate::world_ui::test_support::type_into;

    /// The order's transaction and length.
    fn transaction_of(order: &ItemOrder) -> Option<(u8, u8)> {
        match order {
            ItemOrder::Transact(TransactOrder::String { transaction, text }) => {
                Some((*transaction, text.len))
            }
            _ => None,
        }
    }

    /// Two invented characters, out of name order.
    fn roster() -> Arc<PregameCharacters> {
        use eden_client::CharacterName;
        use eden_client::pregame::CharacterCard;
        let mut r = PregameCharacters::from_login(0, 0, Vec::new());
        for name in ["Synthetic Bravo", "Synthetic Alpha"] {
            r.push(CharacterCard {
                name: CharacterName::new(name.to_owned()),
                error: 0,
                last_outpost: 449,
                campaign: 1,
                level: 20,
                is_pvp: false,
                helm_shown: true,
                has_guild: false,
                primary_profession: 1,
                secondary_profession: 0,
                appearance_word: 0,
                worn: Vec::new(),
                dye: Vec::new(),
                beta_modes: eden_client::qol::beta_modes::BetaModes::NONE,
            });
        }
        Arc::new(r)
    }

    fn units(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    /// The rows sort by name and the account's own name is chosen, so
    /// Accept Name starts off; choosing the other row turns it on.
    /// Fails when the roster's order is kept, or Accept is on for the account's
    /// own name. Assumed: the first row is chosen when no row is the account's.
    #[test]
    fn the_account_row_is_chosen_and_cannot_be_accepted() {
        let mut tree = tree();
        let mut host = AcctNameHost::default();
        host.set_inputs(Some(roster()), Some(&units("Synthetic Bravo")));
        host.open();
        host.frame(&mut tree, StringKey::Id(3));
        host.frame(&mut tree, StringKey::Id(3));
        let w = host.window.as_ref().expect("the window");
        let (accept, rows) = (w.accept_button(), w.rows().to_vec());
        let slots: Vec<usize> = rows
            .iter()
            .filter_map(|&r| {
                tree.control_mut::<eden_ui::game::vendor::acct_name::NameRow>(r)
                    .map(|c| c.slot())
            })
            .collect();
        assert_eq!(slots, [1, 0], "Alpha before Bravo");
        assert_eq!(w.chosen(&mut tree), Some(0), "the account's row");
        assert!(!tree.is_enabled(accept));
        let alpha = rows.first().copied().expect("a row");
        assert!(host.on_notify(&mut tree, Notify::Activated(alpha)));
        host.frame(&mut tree, StringKey::Id(3));
        assert!(tree.is_enabled(accept));
    }

    /// `195 {0}` opens the page over the roster; Accept Name opens the
    /// confirm; its Accept stays off until the chosen name is typed
    /// exactly, then sends `CtoS 78 {0, name}` once; `198 {0, 1}` shows the
    /// 30-day box; `204 {0}` posts the line and closes. Goodbye sends
    /// nothing. Fails on a send without the confirm, twice, or with a wrong
    /// name, or the page left open after `204`.
    #[test]
    fn the_page_sends_78_after_the_typed_confirm() {
        let mut tree = tree();
        let mut host = AcctNameHost::default();
        let roster = roster();
        host.set_inputs(Some(Arc::clone(&roster)), None);
        host.open();
        host.frame(&mut tree, StringKey::Id(3));
        let accept = host.window.as_ref().expect("the window").accept_button();
        host.frame(&mut tree, StringKey::Id(3));
        assert!(tree.is_enabled(accept), "the first row chosen");
        assert!(host.on_notify(&mut tree, Notify::Activated(accept)));
        let d = *host
            .window
            .as_ref()
            .and_then(AcctNameWindow::confirm)
            .expect("the confirm");
        host.frame(&mut tree, StringKey::Id(3));
        assert!(!tree.is_enabled(accept), "the confirm is open");
        assert!(!tree.is_enabled(d.delete), "nothing typed");
        assert!(host.on_notify(&mut tree, Notify::Activated(d.delete)));
        assert!(host.take_orders().is_empty(), "no send unconfirmed");
        assert_eq!(d.slot, 1, "the first row: Alpha");
        type_into(&mut tree, d.edit, "Synthetic Alph");
        host.frame(&mut tree, StringKey::Id(3));
        assert!(!tree.is_enabled(d.delete), "a prefix");
        type_into(&mut tree, d.edit, "a");
        let name = units("Synthetic Alpha");
        host.frame(&mut tree, StringKey::Id(3));
        assert!(tree.is_enabled(d.delete));
        assert!(host.on_notify(&mut tree, Notify::Activated(d.delete)));
        let orders = host.take_orders();
        assert_eq!(
            orders.iter().filter_map(transaction_of).collect::<Vec<_>>(),
            [(0, u8::try_from(name.len()).unwrap_or(0))]
        );
        host.frame(&mut tree, StringKey::Id(3));
        assert!(!tree.is_enabled(accept), "issued");
        host.on_error(1);
        assert_eq!(host.pending_error, Some(0xe593));
        host.frame(&mut tree, StringKey::Id(3));
        assert!(tree.is_enabled(accept), "the error frees Accept Name");
        host.on_success();
        assert!(host.is_open(), "nothing out: 204 changes nothing");
        assert_eq!(host.take_lines(), Vec::<Vec<u16>>::new());
        let goodbye = host.window.as_ref().expect("the window").goodbye_button();
        assert!(host.on_notify(&mut tree, Notify::Activated(goodbye)));
        assert!(!host.is_open());
        assert!(host.take_orders().is_empty(), "Goodbye sends nothing");
        host.frame(&mut tree, StringKey::Id(3));
        assert!(host.window.is_none());
    }

    /// The vendor dispatch: `195 {0}` reaches the page, `198 {0, …}` and
    /// `204 {0}` reach it, another service's page drops it. Fails when service
    /// 0 is routed to the merchant session.
    #[test]
    fn service_zero_reaches_the_account_name_page() {
        use eden_link::game::{CharacterMisc, ItemMessage, TransactionEvent};
        let mut host = super::super::VendorHost::default();
        host.pump(&ItemMessage::Service(CharacterMisc::ServiceBasic {
            transaction: 0,
            value: 0,
        }));
        assert!(host.acct.is_open());
        assert_eq!(host.page_count(), 0, "no merchant page");
        host.pump(&ItemMessage::Service(CharacterMisc::ServiceError {
            transaction: 0,
            error: 2,
        }));
        host.pump(&ItemMessage::Service(CharacterMisc::Transaction {
            event: TransactionEvent::ServiceSuccess,
            transaction: 0,
        }));
        assert!(host.acct.is_open(), "nothing out");
        host.pump(&ItemMessage::Service(CharacterMisc::ServiceBasic {
            transaction: 8,
            value: 100,
        }));
        assert!(!host.acct.is_open(), "the registrar's page replaces it");
    }
}
