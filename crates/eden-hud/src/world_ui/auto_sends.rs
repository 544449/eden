//! GWToolbox's four automatic senders in the world
//! (`eden_client::qol::auto_sends`), each behind its own switch, all off by
//! default. Each decision becomes the client's own `CtoS`, logged:
//!
//! - A locked chest's key / lockpick option (`StoC 126` / `266`): the
//!   open dialog's reply, as its click (`CtoS 83` / `59`), next frame.
//! - A warmup notify of Unyielding Aura: `CtoS 41` per buff of it the
//!   caster maintains (`EffectHost::buffs_of`, the `63`/`64` sources).
//! - `472 RedirectOffer` while leading: `CtoS 167` under
//!   `SelectOffer`'s guard (`473`'s state, the selection bit).
//! - A running script's non-zero `256`: `CtoS 99`
//!   (`CinematicHost::take_auto_skip`).
//!
//! Assumed inputs: the lead is the party window's (`PartyHost::is_leader`); a
//! map load (the name context's `Loading`) resets the party context's bits.
//!
//! Eden-original glue; the rules are `eden_client::qol::auto_sends`'.

use eden_client::agent_text::filter::MissionMap;
use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_client::qol::auto_sends::{
    AutoSendPrefs, RedirectOffer, chest_option, unyielding_aura_drops,
};
use eden_link::game::{InteractMessage, ItemMessage, MiscMessage, MissionMessage};

use super::{WorldRequest, WorldUi};

/// The defeat dialog's shot page.
pub(crate) const DEFEAT_PAGE: &str = "defeat_dialog";
/// Set, the shot page shows a member's view (no button); else the leader's.
const DEFEAT_MEMBER_ENV: &str = "EDEN_DEFEAT_MEMBER";

/// The senders' state.
#[derive(Debug, Default)]
pub(crate) struct AutoSendsHost {
    /// The party table's offer bits and redirect state (also
    /// `/enter`'s countdown cancel, `chat_cmds::part2`).
    pub(super) defeat: RedirectOffer,
    /// A key / lockpick option to answer at the next frame.
    chest: Option<u32>,
    /// The defeat dialog (`DlgRedirect`) while it shows.
    dialog: Option<eden_ui::game::redirect_dialog::RedirectDialog>,
    /// `472` came: the dialog (re)opens at the next frame.
    dialog_due: bool,
    /// The lead the dialog last showed.
    dialog_leader: bool,
    /// The shot page shows the leader's view (no party leads offline).
    shot_leader: bool,
}

impl WorldUi {
    /// The four switches.
    fn auto_send_prefs(&self) -> AutoSendPrefs {
        AutoSendPrefs::from_prefs(self.options.prefs())
    }

    /// One item-feed message: the options, the warmups, the offer and
    /// redirect state.
    pub(super) fn auto_sends_item(&mut self, m: &ItemMessage) {
        let prefs = self.auto_send_prefs();
        match m {
            ItemMessage::Interact(InteractMessage::Button { text, id, .. })
                if chest_option(prefs, &text.0) =>
            {
                self.auto_sends.chest = Some(*id);
            }
            &ItemMessage::AgentNotify {
                id,
                agent,
                value,
                float: false,
                ..
            } => {
                let buffs = self.effect_host.buffs_of(agent);
                for buff_id in unyielding_aura_drops(prefs, id, value, &buffs) {
                    tracing::info!(buff = buff_id, "Unyielding Aura recast: CtoS 41 sent");
                    self.requests
                        .push(WorldRequest::Item(ItemOrder::CancelBuff { buff_id }));
                }
            }
            ItemMessage::Mission(MissionMessage::RedirectState { state, b, .. }) => {
                self.auto_sends
                    .defeat
                    .redirect_state(u32::from(*state), u32::from(*b));
            }
            ItemMessage::Mission(MissionMessage::EnterCountdown { flag, .. }) => {
                self.auto_sends.defeat.enter_countdown(*flag);
            }
            ItemMessage::PartyBattle(MiscMessage::RedirectCancelError { .. }) => {
                self.auto_sends.defeat.cancel_refused();
            }
            &ItemMessage::PartyBattle(MiscMessage::PartyGlobalStateFlags { flags }) => {
                self.auto_sends.defeat.global_state(flags);
            }
            ItemMessage::RedirectOffer => {
                // The offer opens the dialog; `AutoReturnOnDefeat` presses its
                // button.
                self.auto_sends.dialog_due = true;
                let leader = self.party_host.is_leader();
                if self.auto_sends.defeat.offer(prefs, leader) {
                    tracing::info!(
                        "party defeated: the dialog's button pressed, CtoS 167 SelectOfferRequest sent"
                    );
                    self.requests
                        .push(WorldRequest::game(GameOrder::SelectOffer));
                }
            }
            _ => {}
        }
    }

    /// Each frame: the map loads, the skip, the reply.
    pub(super) fn auto_sends_frame(&mut self) {
        let prefs = self.auto_send_prefs();
        if self.name_context.map == Some(MissionMap::Loading) {
            self.auto_sends.defeat.reset();
        }
        self.cinematic.set_auto_sends(prefs);
        if self.cinematic.take_auto_skip() {
            tracing::info!("cinematic: auto skip, CtoS 99 AbortRequest sent");
            self.requests.push(WorldRequest::CinematicSkip);
        }
        if let Some(option) = self.auto_sends.chest.take() {
            let _ = self.dialog_auto_reply(option);
        }
    }

    /// The defeat dialog each frame. A map load takes it away,
    /// since the Game view goes. A `472` (re)opens it (the old one closed
    /// first). A change of lead updates it.
    pub fn redirect_dialog_frame(&mut self, tree: &mut eden_ui::game::Tree) {
        use eden_ui::game::redirect_dialog::RedirectDialog;
        let host = &mut self.auto_sends;
        if self.name_context.map == Some(MissionMap::Loading) {
            host.dialog_due = false;
            if let Some(d) = host.dialog.take() {
                d.close(tree);
            }
            return;
        }
        let leader = self.party_host.is_leader() || host.shot_leader;
        if std::mem::take(&mut host.dialog_due) {
            if let Some(d) = host.dialog.take() {
                d.close(tree);
            }
            host.dialog = Some(RedirectDialog::open(tree, leader));
            host.dialog_leader = leader;
            return;
        }
        if let Some(d) = host.dialog.as_ref()
            && host.dialog_leader != leader
        {
            d.set_leader(tree, leader);
            host.dialog_leader = leader;
        }
    }

    /// The [`DEFEAT_PAGE`] shot page: the dialog as the
    /// leader sees it, or a member with `EDEN_DEFEAT_MEMBER` (nothing is
    /// offered or sent).
    pub fn open_defeat_shot(&mut self, tree: &mut eden_ui::game::Tree) {
        self.auto_sends.dialog_due = true;
        self.auto_sends.shot_leader = std::env::var_os(DEFEAT_MEMBER_ENV).is_none();
        self.redirect_dialog_frame(tree);
    }

    /// The [`DEFEAT_PAGE`] shot page's dialog closed (the page's end).
    pub fn close_defeat_shot(&mut self, tree: &mut eden_ui::game::Tree) {
        let host = &mut self.auto_sends;
        host.dialog_due = false;
        host.shot_leader = false;
        if let Some(d) = host.dialog.take() {
            d.close(tree);
        }
    }

    /// A press in the defeat dialog. Its button is
    /// the party offer pick (`CtoS 167` under `SelectOffer`'s guard,
    /// nothing else), and its close box removes it. `true` when the notify
    /// was the dialog's.
    pub fn redirect_dialog_notify(
        &mut self,
        tree: &mut eden_ui::game::Tree,
        notify: eden_ui::game::Notify,
    ) -> bool {
        use eden_ui::game::redirect_dialog::RedirectPress;
        let Some(press) = self
            .auto_sends
            .dialog
            .as_ref()
            .and_then(|d| d.notify(notify))
        else {
            return false;
        };
        match press {
            RedirectPress::SelectOffer => {
                let leader = self.party_host.is_leader();
                if self.auto_sends.defeat.select(leader) {
                    tracing::info!("defeat dialog: CtoS 167 SelectOfferRequest sent");
                    self.requests
                        .push(WorldRequest::game(GameOrder::SelectOffer));
                }
            }
            RedirectPress::Closed => {
                if let Some(d) = self.auto_sends.dialog.take() {
                    d.close(tree);
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests;
