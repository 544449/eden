//! When the played character's summary goes out (`CtoA 9`): at a logout, a
//! change of map and the program's end, and never without the switch.

use std::time::Duration;

use super::super::mock::{MockAuthServer, MockCharacter, MockGame, MockPortal, MockRedirect};
use super::super::{Flow, GameRedirect, GameTransport, GameUpdate, TERRITORY_KEEP};
use super::{Agent, FakeClock, FlowStage, FlowUpdate, GameIoError, MapEntry, PASSWORD, Rig, login};
use crate::armory::{EQUIP_SLOTS, EquipSlot};
use crate::instance::ZoneKinds;
use crate::inventory::ItemData;
use crate::qol::beta_modes::BetaModes;
use crate::session::own_summary::OwnCharacter;
use crate::session::play::GameHandoff;
use eden_core::Password;

/// Where the character is left.
const OUTPOST: u32 = 55;

/// [`MockGame`] whose character is known.
#[derive(Debug)]
struct Told {
    mock: MockGame<Agent>,
    own: Option<OwnCharacter>,
}

impl GameTransport for Told {
    type World = Agent;

    fn connect(&mut self, handoff: &GameHandoff) -> Result<(), GameIoError> {
        self.mock.connect(handoff)
    }

    fn poll(&mut self, wait: Duration) -> Result<Option<GameUpdate<Agent>>, GameIoError> {
        self.mock.poll(wait)
    }

    fn own_character(&self) -> Option<OwnCharacter> {
        self.own.clone()
    }

    forward_sends!();

    fn leave(&mut self) -> Result<(), GameIoError> {
        self.mock.leave()
    }

    fn disconnect(&mut self) {
        self.mock.disconnect();
    }
}

type ToldFlow = Flow<MockPortal, MockAuthServer, Told, FakeClock>;

/// The first of the roster, in new armor.
fn own(character: &MockCharacter) -> OwnCharacter {
    let mut slots = [None; EQUIP_SLOTS];
    slots[EquipSlot::Chest.index()] = Some(ItemData {
        file_id: 0x1234,
        flags: 0x4,
        ..ItemData::default()
    });
    OwnCharacter {
        mission: OUTPOST,
        map: 0,
        observer: false,
        start_token: None,
        appearance: character.appearance_word,
        level: character.level,
        secondary: character.secondary_profession,
        helm_shown: true,
        modes: BetaModes::NONE,
        slots,
        own_hall: None,
    }
}

/// A flow in the world with the first character.
fn in_world(rig: Rig, writes: bool) -> ToldFlow {
    let own = rig.auth.roster.first().map(own);
    let mut flow = Flow::new(
        MockPortal::new(rig.portal),
        MockAuthServer::new(rig.auth),
        Told {
            mock: MockGame::new(rig.game),
            own,
        },
        FakeClock::new(),
        rig.config,
    )
    .with_zone_kinds(ZoneKinds::new(vec![2; 4096]).with_flags(vec![0; 4096]));
    if writes {
        flow = flow.with_summary_write();
    }
    flow.sign_in(login(), Password::new(PASSWORD.to_owned()))
        .expect("the login screen admits a sign-in");
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    flow.play(0).expect("play");
    pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_)));
    flow
}

fn pump_until(flow: &mut ToldFlow, done: impl Fn(FlowStage) -> bool) {
    for _ in 0..64 {
        if done(flow.stage()) {
            return;
        }
        flow.pump(Duration::ZERO);
    }
    panic!("the stage never came: {:?}", flow.stage());
}

/// The opcodes from the first `CtoA 9` on.
fn from_the_write(flow: &ToldFlow) -> Vec<u16> {
    let seen = &flow.auth.seen;
    seen.iter().copied().skip_while(|op| *op != 9).collect()
}

/// A logout writes once, before `CtoA 14`, and the screen's card then has the
/// new place.
///
/// Fails when the write comes after the leave's `CtoA 14`.
#[test]
fn a_logout_writes_before_it_says_offline() {
    let mut flow = in_world(Rig::new(), true);
    assert!(flow.auth.summaries.is_empty(), "nothing at the arrival");
    let _ = flow.take_updates();
    flow.leave_world().expect("the world admits a leave");
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    for _ in 0..4 {
        flow.pump(Duration::ZERO);
    }
    assert_eq!(from_the_write(&flow), [9, 14]);
    assert_eq!(flow.auth.summaries.len(), 1);
    let updates = flow.take_updates();
    let roster = updates.iter().rev().find_map(|update| match update {
        FlowUpdate::Roster(roster) => Some(roster),
        _ => None,
    });
    let card = &roster.expect("the new card").characters()[0];
    assert_eq!(u32::from(card.last_outpost), OUTPOST);
}

/// A `421` writes the place left before the next instance is joined.
///
/// Fails when a written card shows only when a reply comes at the screen.
#[test]
fn a_change_of_map_writes_the_place_left() {
    let mut rig = Rig::new();
    rig.game.redirect = Some(MockRedirect {
        to: GameRedirect {
            map_token: 0x1112_1314,
            map_id: 78,
            mission_map: 1,
            territory: TERRITORY_KEEP.cast_unsigned(),
            server: Some(std::net::SocketAddrV4::new([203, 0, 113, 9].into(), 6112)),
            player_token: 0x1516_1718,
        },
        map: MapEntry {
            map_file_id: 292_251,
            spawn: [0.5, -6157.0],
            plane: 2,
        },
    });
    let mut flow = in_world(rig, true);
    for _ in 0..16 {
        flow.pump(Duration::ZERO);
    }
    let [summary] = &flow.auth.summaries[..] else {
        panic!("one write, got {}", flow.auth.summaries.len());
    };
    assert_eq!(u32::from(summary[2]), OUTPOST);
    // Taken while in the world: the card is there when the screen comes.
    let _ = flow.take_updates();
    flow.leave_world().expect("the world admits a leave");
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    assert_eq!(flow.auth.summaries.len(), 1, "nothing new to write");
    let updates = flow.take_updates();
    let at = |what: fn(&FlowUpdate<Agent>) -> bool| updates.iter().position(what);
    let roster = at(|u| matches!(u, FlowUpdate::Roster(_)));
    let screen = at(|u| matches!(u, FlowUpdate::Stage(FlowStage::CharSelect)));
    assert!(roster.is_some() && roster < screen, "the card first");
}

/// The program's end from the world writes too, before the goodbye.
#[test]
fn a_sign_out_from_the_world_writes_before_the_goodbye() {
    let mut flow = in_world(Rig::new(), true);
    flow.sign_out();
    assert_eq!(from_the_write(&flow), [9, 14, 13]);
}

/// Without the switch, or while something of the character is untold, a leave
/// sends what it always did.
///
/// Fails when it writes without the switch.
#[test]
fn nothing_is_written_without_the_switch_or_the_whole_state() {
    for writes in [false, true] {
        let mut flow = in_world(Rig::new(), writes);
        if writes {
            flow.game.own = None;
        }
        flow.leave_world().expect("the world admits a leave");
        pump_until(&mut flow, |s| s == FlowStage::CharSelect);
        assert!(flow.auth.summaries.is_empty(), "switch {writes}");
        assert_eq!(flow.auth.seen.last(), Some(&14));
    }
}

/// A refusal is no failure of the link: character select as always.
#[test]
fn a_refused_summary_ends_nothing() {
    let mut rig = Rig::new();
    rig.auth.summary_error = 5;
    let mut flow = in_world(rig, true);
    flow.leave_world().expect("the world admits a leave");
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    for _ in 0..4 {
        flow.pump(Duration::ZERO);
    }
    assert_eq!(flow.stage(), FlowStage::CharSelect);
    assert_eq!(flow.auth.summaries.len(), 1);
}
