//! The world's side of GWToolbox's desktop
//! notifications (`eden_client::qol::toast`): the triggers raised since the
//! last frame, the switches, the instance type and the controlled agent's
//! dead bit. The shell applies them to the window (`eden_feeds::toast_window`).
//!
//! - **Chat** (`eden_feeds::chat_feed`): whispers, guild, alliance and team chat,
//!   the player's own team lines dropped as GWToolbox drops them; coded
//!   words as the decoded line.
//! - **Party** (`party_feed::toast_trigger::party_trigger`, fed by `eden_feeds::party_feed`'s pump): a
//!   party invite (`453 InvitationReceived`, GWCA's `PARTY_JOIN_REQUEST`) while
//!   leading in an outpost, and the ready check on a member's signal
//!   (`MemberSignal`, GWCA's `PARTY_PLAYER_READY`) in the player's party. Both
//!   decide at the message, as GWToolbox's packet callbacks.
//! - **Resurrection**: the controlled agent's dead bit (`AgentStatus`'s
//!   `0x10`, GWToolbox's `AgentState`), watched by the shell's
//!   `qol::toast::LifeWatch`.
//!
//! Source: GWToolbox++ `ToastNotifications.cpp` (`origin/dev`
//! `090f4ef59`, MIT), through `qol::toast`. GWCA's packet names are
//! labels only.

use eden_client::qol::toast::{ChatBody, Instance, ToastPrefs, Trigger};

use super::WorldUi;
pub use eden_base::world_types::ToastInput;
use eden_feeds::party_feed::toast_trigger::instance_of;

impl WorldUi {
    /// The triggers since the last call, with the switches, the instance
    /// type (`GW::Map::GetInstanceType`; loading is neither) and the
    /// controlled agent's dead bit.
    pub fn toast_input(&mut self) -> ToastInput {
        let controlled = self.party_host.controlled();
        let me = controlled.and_then(|a| self.party_host.player_of(a));
        let mut events: Vec<(Trigger, Option<ChatBody>)> = self
            .chat
            .take_toast_taps()
            .into_iter()
            .filter(|t| !(t.trigger == Trigger::Team && t.slot.map(u32::from) == me))
            .map(|t| (t.trigger, Some(t.text)))
            .collect();
        events.extend(
            self.party_host
                .take_toast_taps()
                .into_iter()
                .map(|t| (t, None)),
        );
        let instance = instance_of(self.name_context.map);
        let me = controlled
            .filter(|_| instance != Instance::Other)
            .and_then(|a| {
                let health = self.party_host.stats().get(a)?;
                Some((
                    a,
                    health.status & eden_client::agent_stats::STATUS_DEAD != 0,
                ))
            });
        ToastInput {
            prefs: ToastPrefs::from_prefs(self.options.prefs()),
            instance,
            events,
            me,
            test: std::mem::take(&mut self.toast_test),
        }
    }

    /// The test notification's outcome on its Options line (a failure's
    /// words in `language`).
    pub fn toast_tested(
        &mut self,
        tree: &mut eden_ui::game::Tree,
        line: &eden_feeds::toast_window::TestLine,
        language: eden_client::ui_strings::Language,
    ) {
        use eden_feeds::toast_window::TestLine;
        let status = eden_ui::game::options::pages::Status::ToastTest;
        match line {
            TestLine::Text(text) => {
                let key = eden_client::ui_strings::StringKey::Eden {
                    text: *text,
                    num: None,
                };
                self.options.set_status(tree, status, Some((key, None)));
            }
            TestLine::Failed(_) => {
                let text = line.render(language);
                self.options
                    .set_status_text(tree, status, Some((&text, None)));
            }
        }
    }
}
