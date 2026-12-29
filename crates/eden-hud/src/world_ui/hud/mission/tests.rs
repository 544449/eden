//! The clocks' buttons from the server's messages to the requests.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use eden_client::auto_tourn::ENTRY_VALUES;
use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_client::session::flow::transport::PartyCommand;
use eden_link::game::{AutoTournEntry, ItemMessage, MiscMessage};
use eden_link::kinds::EncodedText;

use super::super::super::WorldRequest;
use super::*;

/// The world UI of an outpost's party leader.
struct Rig {
    ui: WorldUi,
    tree: Tree,
    res: Resources,
    service: StringService,
}

impl Rig {
    fn new(map_type: u32) -> Self {
        let mut res = eden_ui::game::test_support::resources();
        eden_ui::game::test_support::insert_ascii_faces(&mut res);
        let mut rig = Self {
            ui: WorldUi::default(),
            tree: eden_ui::game::test_support::tree([1280, 800]),
            res,
            service: StringService::unavailable(),
        };
        let player = eden_client::session::flow::mock::MOCK_PLAYER_AGENT.0;
        rig.ui
            .party_host
            .pump(&mut rig.tree, eden_feeds::party_feed::mock_party(player));
        rig.ui.name_context.map = Some(MissionMap::Outpost);
        rig.ui.hud.guild.set_mission(Some(188), Some(map_type));
        rig
    }

    fn pump(&mut self, m: M) {
        self.items(vec![ItemMessage::Mission(m)]);
    }

    fn items(&mut self, items: Vec<ItemMessage>) {
        self.ui.pump_items(items, &mut self.tree);
        let now = self.ui.hud.now_ms();
        self.ui.mission_clock_facts(now);
        let (tree, service) = (&mut self.tree, &mut self.service);
        self.ui.hud.mission.frame(tree, service, now);
        self.ui.hud.mission.layout(tree, &mut self.res);
        self.ui
            .battle_guide_frame(&mut self.tree, &mut self.res, &mut self.service);
    }

    /// `None`: no such button; else whether it takes clicks.
    fn button(&self, child: u8, press: ClockPress) -> Option<bool> {
        let frame = self.ui.hud.mission.clock_button(child, press)?;
        Some(self.tree.is_enabled(frame))
    }

    /// Presses it, and the requests that go out.
    fn press(&mut self, child: u8, press: ClockPress) -> Vec<WorldRequest> {
        let frame = self
            .ui
            .hud
            .mission
            .clock_button(child, press)
            .expect("shown");
        self.ui.requests.clear();
        let taken = self
            .ui
            .mission_clock_notify(&mut self.tree, Notify::Activated(frame));
        assert!(taken);
        // The next frame.
        self.items(Vec::new());
        std::mem::take(&mut self.ui.requests)
    }
}

fn redirect(state: u8, b: u8, text: &[u16]) -> M {
    M::RedirectState {
        state,
        b,
        text: EncodedText(text.to_vec()),
    }
}

fn countdown(seconds: u16, flag: u8) -> M {
    M::EnterCountdown {
        seconds,
        flag,
        text: EncodedText(vec![0x5cf]),
    }
}

fn is_cancel(sent: &[WorldRequest]) -> bool {
    matches!(
        sent,
        [WorldRequest::Item(ItemOrder::Game(
            GameOrder::RedirectCancel
        ))]
    )
}

/// An arena's countdown: Cancel asks the server once and greys; its answer
/// takes the clock away. The flag 0 has no button.
///
/// Fails when the flag is not read or the button is left enabled.
#[test]
fn a_countdown_is_cancelled_once() {
    let mut rig = Rig::new(1);
    rig.pump(redirect(2, 1, &[]));
    assert_eq!(rig.button(CLOCK_REDIRECT, ClockPress::Cancel), None);
    rig.pump(countdown(5, 1));
    let cancel = |rig: &Rig| rig.button(CLOCK_REDIRECT, ClockPress::Cancel);
    assert_eq!(cancel(&rig), Some(true));
    let sent = rig.press(CLOCK_REDIRECT, ClockPress::Cancel);
    assert!(is_cancel(&sent), "{sent:?}");
    assert_eq!(cancel(&rig), Some(false), "grey");
    rig.pump(redirect(0, 0, &[]));
    assert_eq!(cancel(&rig), None, "the clock went");
    // The next one starts fresh.
    rig.pump(redirect(2, 1, &[]));
    rig.pump(countdown(5, 1));
    assert_eq!(cancel(&rig), Some(true));
    rig.pump(countdown(5, 0));
    assert_eq!(cancel(&rig), None, "too late to cancel");
}

/// A guild battle's wait: a text without a time, with Cancel. Fails when only a
/// countdown has the button.
#[test]
fn a_guild_battles_wait_is_cancelled() {
    let mut rig = Rig::new(GUILD_HALL);
    rig.pump(redirect(1, 1, &[0x8101, 0x7351]));
    let sent = rig.press(CLOCK_REDIRECT, ClockPress::Cancel);
    assert!(is_cancel(&sent), "{sent:?}");
    rig.pump(redirect(0, 0, &[]));
    assert_eq!(rig.button(CLOCK_REDIRECT, ClockPress::Cancel), None);
}

/// A game clock has Cancel when it starts in an outpost while the leader's
/// party waits to go somewhere; not in a guild hall, and not without a wait.
/// Fails when any condition is left out.
#[test]
fn an_outposts_clock_is_cancelled_while_the_party_waits() {
    let start = || M::ClockStart {
        text: EncodedText(vec![0x5cf]),
        flags: 0,
        elapsed_ms: 0,
        limit_ms: 60_000,
    };
    let shown = |map_type, state| {
        let mut rig = Rig::new(map_type);
        rig.pump(redirect(state, 0, &[]));
        rig.pump(start());
        rig.button(CLOCK_GAME, ClockPress::Cancel)
    };
    assert_eq!(shown(1, 1), Some(true));
    assert_eq!(shown(1, 0), None);
    assert_eq!(shown(GUILD_HALL, 1), None);
    let mut rig = Rig::new(1);
    rig.ui.name_context.map = Some(MissionMap::Explorable);
    rig.pump(redirect(1, 0, &[]));
    rig.pump(start());
    assert_eq!(rig.button(CLOCK_GAME, ClockPress::Cancel), None);
}

/// A tournament's waiting clock: its information opens the tournament's
/// window and is grey while that is open; Enter registers the party.
/// Fails when the clock is not drawn.
#[test]
fn a_tournaments_wait_has_its_buttons() {
    let mut rig = Rig::new(GUILD_HALL);
    let mut values = [0; ENTRY_VALUES];
    (values[0], values[1], values[21]) = (1, 0x7100, 2);
    (values[3], values[6]) = (1000, 1090);
    let tournament = |m| ItemMessage::AutoTourn(m);
    rig.items(vec![
        tournament(MiscMessage::AutoTournEntry {
            entry: AutoTournEntry { id: 3, values },
            update: false,
        }),
        tournament(MiscMessage::AutoTournParticipate {
            id: 3,
            sub: 1,
            state: 4,
            name: EncodedText(vec![0x41]),
            update: false,
        }),
    ]);
    let info = |rig: &Rig| rig.button(CLOCK_PARTY_WAIT, ClockPress::Information);
    assert_eq!(info(&rig), Some(true));
    assert_eq!(rig.button(CLOCK_PARTY_WAIT, ClockPress::Cancel), None);
    let sent = rig.press(CLOCK_PARTY_WAIT, ClockPress::Enter);
    assert!(
        matches!(
            &sent[..],
            [WorldRequest::Party(PartyCommand::BattleRegister)]
        ),
        "{sent:?}"
    );
    let _ = rig.press(CLOCK_PARTY_WAIT, ClockPress::Information);
    let (tree, service) = (&mut rig.tree, &mut rig.service);
    rig.ui.hud.auto_tourn.frame(tree, service);
    rig.items(Vec::new());
    assert_eq!(info(&rig), Some(false), "its window is open");
}
