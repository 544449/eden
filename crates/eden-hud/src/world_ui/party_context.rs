//! The gamepad's Y (`0x135`) — the party's context offer
//! (`eden_ui::game::party_context`). The client's rules:
//!
//! - The key asks the party window, unless it is hidden.
//! - Nothing on an explorable map, where mission flag `0x80000` forbids forming
//!   parties, or with no active target. A selected roster member that may be
//!   kicked gets the kick offer (not in Eden: its roster has no member
//!   selection, and a kick is never sent without the dialog); else an active
//!   target that may be invited gets the invite offer.
//! - Accept → the invite test again, the invite sent; the dialog hides. Cancel
//!   closes it.
//!
//! The header is text `0x136ed` / `0x136ee` with the name; Eden takes the
//! agent's coded name for both (assumed: a player's character name is its
//! agent's).

use eden_client::agent_text::filter::MissionMap;
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_feeds::wire_release::release_all;
use eden_ui::game::party::InviteTarget;
use eden_ui::game::party_context::{
    INVITE_ACCEPT, INVITE_AGENT, INVITE_PLAYER, PartyContextDialog, PartyContextPress,
};
use eden_ui::game::{Notify, Tree};

use super::WorldUi;

/// The form-parties test's mission flag.
const NO_PARTIES_FLAG: u32 = 0x8_0000;

/// The open offer, its target and its header's wire handle.
#[derive(Debug, Default)]
pub(crate) struct PartyContextHost {
    open: Option<(PartyContextDialog, InviteTarget, WireHandle)>,
    /// Y was pressed; the offer opens at the next string pass.
    pending: bool,
    /// Headers to give back to the service.
    released: Vec<WireHandle>,
}

impl WorldUi {
    /// `0x135`: ask for the offer (built in [`Self::party_context_frame`],
    /// which has the string service).
    pub(super) fn party_context_key(&mut self) {
        self.party_context.pending = true;
    }

    /// Once a frame, with the strings: release closed headers; open a
    /// pending offer when the client's rules admit one.
    pub fn party_context_frame(&mut self, tree: &mut Tree, service: &mut StringService) {
        release_all(service, std::mem::take(&mut self.party_context.released));
        if !std::mem::take(&mut self.party_context.pending) || self.party_context.open.is_some() {
            return;
        }
        if self.name_context.map == Some(MissionMap::Explorable)
            || self.party_host.mission_flags() & NO_PARTIES_FLAG != 0
        {
            return;
        }
        let Some(agent) = self.selected else {
            return;
        };
        let Some(target) = self.party_host.context_invite() else {
            return;
        };
        let template = match target {
            InviteTarget::Player(_) => INVITE_PLAYER,
            InviteTarget::Agent(_) => INVITE_AGENT,
        };
        let Some(wire) = self
            .name_context
            .names
            .get(&agent)
            .and_then(|name| eden_client::agent_text::names::naming(template, name, None))
        else {
            return;
        };
        let handle = service.submit_wire(wire);
        let dialog = PartyContextDialog::open(tree, StringKey::Wire(handle), INVITE_ACCEPT);
        self.party_context.open = Some((dialog, target, handle));
    }

    /// The interaction-dialog close: the offer goes, nothing sent.
    pub(super) fn party_context_close(&mut self, tree: &mut Tree) {
        self.party_context.pending = false;
        if let Some((dialog, _, handle)) = self.party_context.open.take() {
            dialog.close(tree);
            self.party_context.released.push(handle);
        }
    }

    /// A press in the offer: Accept invites (re-checked) and hides it;
    /// Cancel closes it. `true` when the notify was the offer's.
    pub(super) fn party_context_notify(&mut self, tree: &mut Tree, notify: Notify) -> bool {
        let Some(press) = self
            .party_context
            .open
            .as_ref()
            .and_then(|(d, ..)| d.notify(notify))
        else {
            return false;
        };
        if let Some((dialog, target, handle)) = self.party_context.open.take() {
            if press == PartyContextPress::Accept {
                self.party_host.context_accept(target);
            }
            dialog.close(tree);
            self.party_context.released.push(handle);
        }
        true
    }
}
