//! GWToolbox's completed-mission prompt
//! (`eden_client::timers::enter_prompt`) on the party window's Enter Mission.
//! When the rule asks, the press's `CtoS 165 {1}` is held back and a yes/no box
//! (the client's message box form, `dlg_msg::MsgBox`) asks to switch the mode;
//! yes sends `CtoS 155` (the other mode) then the entry, no sends the entry;
//! the answer holds until the next map. Default on, as GWToolbox
//! (`GameSettings.h:70`); off, the press goes out unchanged.
//!
//! Inputs: the map's mission bits from the maps (`crate::map_view` →
//! [`super::WorldUi::enter_prompt_frame`]), the exe's mission table, the
//! party window's hard mode and its `StoC 112` gate, the party's players.
//!
//! Eden-original glue; the rules are `eden_client::timers::enter_prompt`'s.

use eden_client::agent_text::filter::MissionMap;
use eden_client::eden_text::EdenText;
use eden_client::options::{EdenPref, PrefId};
use eden_client::salvage::{CONFIRM_NO, CONFIRM_YES};
use eden_client::session::flow::PartyCommand;
use eden_client::timers::enter_prompt::{
    self as ep, Answer, AreaInfo, Bits, EnterInputs, Order, Prompt,
};
use eden_client::ui_missions::MissionNames;
use eden_client::ui_strings::StringKey;
use eden_ui::game::dlg_msg::{MsgBox, SLOT_NO, SLOT_YES};
use eden_ui::game::{Notify, Tree};

use super::WorldRequest;

/// The box's identity.
const PROMPT_NAME: &str = "EdenEnterPrompt";

/// The prompt's state.
#[derive(Debug, Default)]
pub(crate) struct EnterHost {
    /// The open box.
    open: Option<MsgBox>,
    /// Its answer, for the next frame.
    answer: Option<Answer>,
    /// `mission_prompted`: answered since the map loaded.
    prompted: bool,
    /// The current map, its mission bits and its vanquish bit (the maps').
    here: Option<(u32, Bits, bool)>,
    /// The map the answer belongs to (a new one clears it: `kMapLoaded`).
    map_seen: Option<(Option<u32>, Option<MissionMap>)>,
    /// The exe's mission table (read once).
    missions: Option<MissionNames>,
    /// The current map's table columns, read once per map.
    info: Option<(u32, Option<AreaInfo>)>,
}

impl EnterHost {
    /// Opens the box asking `p` (an open one goes first).
    fn open_box(&mut self, tree: &mut Tree, p: Prompt) {
        let body = match p {
            Prompt::ToNormal => EdenText::EnterPromptToNormal,
            Prompt::ToHard => EdenText::EnterPromptToHard,
        };
        if let Some(b) = self.open.take() {
            b.close(tree);
        }
        let buttons = [(SLOT_YES, CONFIRM_YES), (SLOT_NO, CONFIRM_NO)];
        self.open = Some(MsgBox::open(
            tree,
            PROMPT_NAME,
            StringKey::Eden {
                text: body,
                num: None,
            },
            &buttons,
        ));
    }

    /// The shot page: the box asking to switch to hard mode.
    pub(crate) fn open_shot(&mut self, tree: &mut Tree) {
        self.open_box(tree, Prompt::ToHard);
    }

    /// Closes the box (a shot page's reset).
    pub(crate) fn close(&mut self, tree: &mut Tree) {
        if let Some(b) = self.open.take() {
            b.close(tree);
        }
        self.answer = None;
    }
}

impl super::WorldUi {
    /// The party window's orders: an Enter Mission the prompt asks about is
    /// held back while its box opens; the rest pass.
    pub(super) fn enter_prompt_filter(
        &mut self,
        tree: &mut Tree,
        commands: Vec<PartyCommand>,
    ) -> Vec<PartyCommand> {
        let mut out = Vec::with_capacity(commands.len());
        for c in commands {
            if c == PartyCommand::EnterMission
                && let Some(p) = self.enter_prompt_ask()
            {
                tracing::info!(?p, "enter prompt: the entry is held for the answer");
                self.enter.open_box(tree, p);
                continue;
            }
            out.push(c);
        }
        out
    }

    /// `CheckPromptBeforeEnterMission`'s inputs now, and its answer.
    fn enter_prompt_ask(&mut self) -> Option<Prompt> {
        let (map, bits, vanquished) = self.enter.here?;
        let info = match self.enter.info {
            Some((m, info)) if m == map => info,
            _ => {
                let missions = self
                    .enter
                    .missions
                    .get_or_insert_with(|| eden_base::game_tables::exe_tables().0);
                let info = u16::try_from(map).ok().and_then(|m| {
                    Some(AreaInfo {
                        campaign: missions.chapter(m)?,
                        continent: missions.continent(m)?,
                        kind: missions.kind_flags(m)?.0,
                    })
                });
                self.enter.info = Some((map, info));
                info
            }
        };
        let inputs = EnterInputs {
            on: self
                .options
                .prefs()
                .get(PrefId::Eden(EdenPref::EnterPrompt))
                != 0,
            prompted: self.enter.prompted,
            players: u32::try_from(self.party_host.client_players().len()).unwrap_or(u32::MAX),
            map,
            info,
            bits,
            vanquished,
            hard: self.party_host.hard_mode(),
            hard_unlocked: self.party_host.hard_mode_allowed(),
        };
        ep::prompt(&inputs)
    }

    /// A notify for the open box: its answer, for the next frame.
    pub(super) fn enter_prompt_notify(&mut self, n: Notify) -> bool {
        let Some(b) = self.enter.open.as_ref() else {
            return false;
        };
        if !b.owns(n) {
            return false;
        }
        match b.pressed(n) {
            Some(SLOT_YES) => self.enter.answer = Some(Answer::Yes),
            Some(SLOT_NO) => self.enter.answer = Some(Answer::No),
            _ => {}
        }
        true
    }

    /// Each frame: the maps' bits for the current map, a new map's reset,
    /// and an answer's orders (yes: the other mode, then the entry).
    pub fn enter_prompt_frame(&mut self, tree: &mut Tree, here: Option<(u32, Bits, bool)>) {
        self.enter.here = here;
        let seen = Some((self.alcohol.mission(), self.name_context.map));
        if self.enter.map_seen != seen {
            self.enter.map_seen = seen;
            self.enter.prompted = false;
            if let Some(b) = self.enter.open.take() {
                b.close(tree);
            }
            self.enter.answer = None;
        }
        let Some(answer) = self.enter.answer.take() else {
            return;
        };
        if let Some(b) = self.enter.open.take() {
            b.close(tree);
        }
        self.enter.prompted = true;
        let hard = self.party_host.hard_mode();
        tracing::info!(?answer, hard, "enter prompt: answered");
        for o in answer.orders(hard) {
            let c = match o {
                Order::HardMode(on) => PartyCommand::HardMode(on),
                Order::Enter => PartyCommand::EnterMission,
            };
            self.requests.push(WorldRequest::Party(c));
        }
    }
}

#[cfg(test)]
mod tests {
    use eden_client::agent_text::filter::MissionMap;
    use eden_client::options::{EdenPref, PrefId};
    use eden_client::session::flow::PartyCommand;
    use eden_client::timers::enter_prompt::{AreaInfo, Bits, region_type};
    use eden_link::game::ItemMessage;
    use eden_ui::game::dlg_msg::{SLOT_NO, SLOT_YES};
    use eden_ui::game::{FrameId, Notify, Tree};

    use crate::world_ui::WorldUi;

    use crate::world_ui::test_support::stepped_1280x800 as tree;
    use eden_feeds::world_request::WorldRequest;

    /// A Nightfall mission outpost (the table's columns, given here).
    const MISSION: AreaInfo = AreaInfo {
        campaign: 3,
        continent: 4,
        kind: region_type::MISSION_OUTPOST,
    };
    /// Done in normal mode (mission and bonus), not in hard mode.
    const NM_DONE: Bits = Bits {
        completed: true,
        bonus: true,
        completed_hm: false,
        bonus_hm: false,
    };

    /// In outpost `map` with `bits`, its columns known, hard mode allowed
    /// (`StoC 112`), normal mode.
    fn ui_at(map: u32, bits: Bits) -> (WorldUi, Tree) {
        let mut tree = tree();
        let mut ui = WorldUi::default();
        ui.alcohol.set_mission(Some(map));
        ui.name_context.map = Some(MissionMap::Outpost);
        ui.enter.info = Some((map, Some(MISSION)));
        ui.party_host
            .pump_stats(&mut tree, &[ItemMessage::HardModeAllowed { allowed: 1 }]);
        ui.enter_prompt_frame(&mut tree, Some((map, bits, false)));
        (ui, tree)
    }

    /// The open box's `slot` button.
    fn button(tree: &Tree, slot: u32) -> FrameId {
        let window = tree
            .find_child_by_name(tree.root(), super::PROMPT_NAME)
            .expect("the box");
        tree.child(window, slot).expect("the button")
    }

    fn party(ui: &WorldUi) -> Vec<PartyCommand> {
        ui.requests
            .iter()
            .filter_map(|r| match r {
                WorldRequest::Party(c) => Some(*c),
                _ => None,
            })
            .collect()
    }

    /// No prompt — the switch off, or the mission not done in either mode,
    /// or done in both: the press passes unchanged, no box.
    #[test]
    fn without_a_prompt_the_entry_passes() {
        let both = Bits {
            completed_hm: true,
            bonus_hm: true,
            ..NM_DONE
        };
        for (bits, on) in [(NM_DONE, false), (Bits::default(), true), (both, true)] {
            let (mut ui, mut tree) = ui_at(500, bits);
            ui.set_option_pref(PrefId::Eden(EdenPref::EnterPrompt), u32::from(on));
            let out = ui.enter_prompt_filter(&mut tree, vec![PartyCommand::EnterMission]);
            assert_eq!(out, [PartyCommand::EnterMission], "{bits:?} on {on}");
            assert!(ui.enter.open.is_none());
        }
    }

    /// Normal mode over a mission done in normal mode only: the press is
    /// held and the box opens; nothing goes out before the answer; yes sends
    /// hard mode on, then the entry, once; no sends the entry; the next
    /// press passes (answered for this map); a new map asks again.
    /// Fails when the press passes while the box opens, or yes skips the mode
    /// switch.
    #[test]
    fn the_answer_switches_the_mode_then_enters() {
        for (slot, want) in [
            (
                SLOT_YES,
                vec![PartyCommand::HardMode(true), PartyCommand::EnterMission],
            ),
            (SLOT_NO, vec![PartyCommand::EnterMission]),
        ] {
            let (mut ui, mut tree) = ui_at(500, NM_DONE);
            let out = ui.enter_prompt_filter(&mut tree, vec![PartyCommand::EnterMission]);
            assert!(out.is_empty(), "held");
            assert!(ui.enter.open.is_some(), "the box");
            ui.enter_prompt_frame(&mut tree, Some((500, NM_DONE, false)));
            assert!(party(&ui).is_empty(), "nothing before the answer");
            let b = button(&tree, slot);
            assert!(ui.enter_prompt_notify(Notify::Activated(b)));
            ui.enter_prompt_frame(&mut tree, Some((500, NM_DONE, false)));
            assert_eq!(party(&ui), want);
            assert!(ui.enter.open.is_none(), "the box closed");
            ui.enter_prompt_frame(&mut tree, Some((500, NM_DONE, false)));
            assert_eq!(party(&ui), want, "once");
            let again = ui.enter_prompt_filter(&mut tree, vec![PartyCommand::EnterMission]);
            assert_eq!(again, [PartyCommand::EnterMission], "answered");
            // A new map: asked again.
            ui.alcohol.set_mission(Some(501));
            ui.enter.info = Some((501, Some(MISSION)));
            ui.enter_prompt_frame(&mut tree, Some((501, NM_DONE, false)));
            let held = ui.enter_prompt_filter(&mut tree, vec![PartyCommand::EnterMission]);
            assert!(held.is_empty(), "asked again on a new map");
        }
    }
}
