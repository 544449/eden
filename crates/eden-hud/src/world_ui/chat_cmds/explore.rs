//! (OURS): `/explore` in the world, and
//! the yes/no box that asks before the view detaches in an explorable area.
//! The command only waits here; the map view takes it and decides
//! (`map_view::detached`: toggles in an outpost, asks once an instance in an
//! explorable, refuses while loading, observing, dead or in a cinematic).
//! The box is the client's message box form (`dlg_msg::MsgBox`), as
//! `enter_prompt`'s. Nothing here is sent.
//!
//! Eden-original; the client has no such command.

use eden_client::eden_text::EdenText;
use eden_client::salvage::{CONFIRM_NO, CONFIRM_YES};
use eden_client::ui_strings::StringKey;
use eden_ui::game::dlg_msg::{MsgBox, SLOT_NO, SLOT_YES};
use eden_ui::game::{Notify, Tree};

use super::super::WorldUi;

/// The box's identity (**OURS**).
const PROMPT_NAME: &str = "EdenExplorePrompt";

/// `/explore`'s state in the game layer.
#[derive(Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent one-frame requests and flags, not a mode"
)]
pub(crate) struct ExploreHost {
    /// `/explore` was typed since the map view last asked.
    asked: bool,
    /// `/bug` was typed since the map view last asked.
    bug_asked: bool,
    /// The open confirm box.
    open: Option<MsgBox>,
    /// Its answer (yes: `true`), for the map view.
    answer: Option<bool>,
    /// The view is detached ([`WorldUi::set_explore_detached`]).
    detached: bool,
    /// The party window shows while
    /// detached (an incoming invite, or its key).
    party: bool,
    /// The list the tree hides by has the party window.
    party_applied: bool,
}

/// The windows a detached view keeps,
/// by frame name; every other named window and HUD piece hides
/// (`Tree::set_hud_kept`). The chat, the guild, the friends, Options, the
/// Eden main window, the bags, the storage (the client's and Eden's account
/// one), the equipment (the player's and the heroes'), and `/explore`'s own
/// box.
const KEPT: &[&str] = &[
    eden_ui::game::chat::form::WINDOW,
    eden_ui::game::guild_window::FRAME_NAME,
    eden_ui::game::friends_window::FRAME_NAME,
    eden_ui::game::options::FRAME_NAME,
    eden_ui::game::main_window::FRAME_NAME,
    "InvAggregate",
    "InvAccount",
    "Inventory",
    crate::world_ui::account_inv::FRAME_NAME,
    PROMPT_NAME,
    // The incoming trade request's prompt (and the trade
    // it opens, which brings the view back first).
    "DlgTrade",
];

/// [`KEPT`] and the party window.
const KEPT_PARTY: &[&str] = &[
    eden_ui::game::chat::form::WINDOW,
    eden_ui::game::guild_window::FRAME_NAME,
    eden_ui::game::friends_window::FRAME_NAME,
    eden_ui::game::options::FRAME_NAME,
    eden_ui::game::main_window::FRAME_NAME,
    "InvAggregate",
    "InvAccount",
    "Inventory",
    crate::world_ui::account_inv::FRAME_NAME,
    PROMPT_NAME,
    "DlgTrade",
    PARTY_NAME,
];

/// The party window's frame name (`eden_ui::game::party`).
const PARTY_NAME: &str = "Party";

impl WorldUi {
    /// The map view's detached state, each frame.
    pub const fn set_explore_detached(&mut self, on: bool) {
        if self.explore.detached != on {
            // Hidden again each time the view detaches.
            self.explore.party = false;
        }
        self.explore.detached = on;
    }

    /// An incoming party invite shows the party window
    /// in a detached view.
    pub const fn explore_invited(&mut self) {
        self.explore.party |= self.explore.detached;
    }

    /// The party window's key in a detached view shows
    /// or hides it there; `false` when the view is not detached.
    pub const fn explore_party_key(&mut self) -> bool {
        if self.explore.detached {
            self.explore.party = !self.explore.party;
        }
        self.explore.detached
    }

    /// Hides the game HUD but [`KEPT`] while the view is
    /// detached, and shows it again after.
    pub fn explore_hud(&mut self, tree: &mut Tree) {
        let host = &mut self.explore;
        if host.party_applied != host.party {
            // The tree takes a list only from none.
            tree.set_hud_kept(None);
            host.party_applied = host.party;
        }
        let kept = if host.party { KEPT_PARTY } else { KEPT };
        tree.set_hud_kept(host.detached.then_some(kept));
    }

    /// Whether the incoming trade prompt's View was
    /// pressed since the last call.
    pub const fn take_explore_trade_viewed(&mut self) -> bool {
        self.inventory_host.take_trade_viewed()
    }

    /// `/explore`: waits for the map view.
    pub(super) fn cmd_explore(&mut self) {
        tracing::info!("/explore: asked, local");
        self.explore.asked = true;
    }

    /// Whether `/explore` was typed since the last call.
    pub fn take_explore_asked(&mut self) -> bool {
        std::mem::take(&mut self.explore.asked)
    }

    /// `/bug`: the map view grabs the frame and opens the bug report window.
    pub(super) fn cmd_bug(&mut self) {
        tracing::info!("/bug: the bug report asked for, local");
        self.explore.bug_asked = true;
    }

    /// Whether `/bug` was typed since the last call.
    pub fn take_bug_asked(&mut self) -> bool {
        std::mem::take(&mut self.explore.bug_asked)
    }

    /// Opens the box asking whether to detach in an explorable area (an
    /// open one goes first).
    pub fn explore_confirm(&mut self, tree: &mut Tree) {
        self.explore_confirm_close(tree);
        let buttons = [(SLOT_YES, CONFIRM_YES), (SLOT_NO, CONFIRM_NO)];
        self.explore.open = Some(MsgBox::open(
            tree,
            PROMPT_NAME,
            StringKey::Eden {
                text: EdenText::ExploreConfirm,
                num: None,
            },
            &buttons,
        ));
    }

    /// Closes the box unanswered (a new instance).
    pub fn explore_confirm_close(&mut self, tree: &mut Tree) {
        if let Some(open) = self.explore.open.take() {
            open.close(tree);
        }
        self.explore.answer = None;
    }

    /// The box's answer once it has one (yes: `true`); the box closes.
    pub fn take_explore_answer(&mut self, tree: &mut Tree) -> Option<bool> {
        let answer = self.explore.answer.take()?;
        if let Some(open) = self.explore.open.take() {
            open.close(tree);
        }
        Some(answer)
    }

    /// A notify for the open box: its answer, for the next frame.
    pub fn explore_notify(&mut self, n: Notify) -> bool {
        let Some(open) = self.explore.open.as_ref() else {
            return false;
        };
        if !open.owns(n) {
            return false;
        }
        match open.pressed(n) {
            Some(SLOT_YES) => self.explore.answer = Some(true),
            Some(SLOT_NO) => self.explore.answer = Some(false),
            _ => {}
        }
        true
    }

    /// One of the explorer view's lines, local.
    pub fn explore_line(&mut self, text: EdenText) {
        self.cmd_line(text);
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::WorldUi;

    /// `/bug` is taken out of the chat (nothing sent) and arms the map
    /// view's triage capture once. Catches the line going to the server or the
    /// arm lost or repeated.
    #[test]
    fn slash_bug_arms_the_triage_capture_once_and_sends_nothing() {
        let mut ui = WorldUi::default();
        let typed: Vec<u16> = "/bug".encode_utf16().collect();
        assert!(ui.chat_command(&typed), "taken as a command");
        assert!(ui.take_requests().is_empty(), "nothing sent");
        assert!(ui.take_bug_asked(), "armed");
        assert!(!ui.take_bug_asked(), "once");
    }
}
