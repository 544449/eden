//! The redirect's edge arms: a `StoC 421` that answers a leave, and
//! a redirect whose next connect fails. The mock game link is wrapped so a
//! test can say what the server sends after `CtoS 8` and when a connect
//! fails; nothing dials (the redirect names TEST-NET only).

use std::collections::VecDeque;
use std::net::SocketAddrV4;
use std::time::Duration;

use super::super::mock::{MockGame, MockRedirect};
use super::super::{GameRedirect, GameTransport, GameUpdate, TERRITORY_KEEP};
use super::pump_until;
use super::{
    Agent, FakeClock, FlowFailure, FlowStage, FlowUpdate, GameIoError, MAP, MapEntry, PASSWORD,
    Rig, failure, login,
};
use crate::session::flow::Flow;
use crate::session::flow::mock::{MockAuthServer, MockPortal};
use crate::session::play::GameHandoff;
use eden_core::Password;

type WireFlow = Flow<MockPortal, MockAuthServer, Wire, FakeClock>;

/// TEST-NET-3: the mocks never dial it.
const NEXT: [u8; 4] = [203, 0, 113, 9];
/// An invented port.
const PORT: u16 = 6112;
/// The next instance's mission id (invented).
const NEXT_MAP_ID: u32 = 78;

fn next_instance() -> GameRedirect {
    GameRedirect {
        map_token: 0x1112_1314,
        map_id: NEXT_MAP_ID,
        mission_map: 1,
        territory: TERRITORY_KEEP.cast_unsigned(),
        server: Some(SocketAddrV4::new(NEXT.into(), PORT)),
        player_token: 0x1516_1718,
    }
}

/// [`MockGame`] with a test's hand on the wire.
#[derive(Debug)]
struct Wire {
    mock: MockGame<Agent>,
    /// Answered before the mock's own updates.
    queued: VecDeque<GameUpdate<Agent>>,
    /// What the server sends in answer to `CtoS 8` (with the mock's
    /// `ignore_leave`, instead of its close).
    on_leave: Option<GameUpdate<Agent>>,
    /// The connect, counted from 1, from which every connect fails.
    refuse_from: Option<u32>,
    /// Connects asked for.
    connect_calls: u32,
    /// Polls of the link after a connect failed.
    polls_after_refusal: u32,
    refused: bool,
}

impl GameTransport for Wire {
    type World = Agent;

    fn connect(&mut self, handoff: &GameHandoff) -> Result<(), GameIoError> {
        self.connect_calls = self.connect_calls.saturating_add(1);
        if self
            .refuse_from
            .is_some_and(|from| self.connect_calls >= from)
        {
            self.refused = true;
            return Err(GameIoError::Connect);
        }
        self.mock.connect(handoff)
    }

    fn poll(&mut self, wait: Duration) -> Result<Option<GameUpdate<Agent>>, GameIoError> {
        if self.refused {
            self.polls_after_refusal = self.polls_after_refusal.saturating_add(1);
        }
        match self.queued.pop_front() {
            Some(update) => Ok(Some(update)),
            None => self.mock.poll(wait),
        }
    }

    forward_sends!();

    fn leave(&mut self) -> Result<(), GameIoError> {
        self.mock.leave()?;
        self.queued.extend(self.on_leave.take());
        Ok(())
    }

    fn disconnect(&mut self) {
        self.mock.disconnect();
        self.queued.clear();
    }
}

fn build(rig: Rig, on_leave: Option<GameUpdate<Agent>>, refuse_from: Option<u32>) -> WireFlow {
    Flow::new(
        MockPortal::new(rig.portal),
        MockAuthServer::new(rig.auth),
        Wire {
            mock: MockGame::new(rig.game),
            queued: VecDeque::new(),
            on_leave,
            refuse_from,
            connect_calls: 0,
            polls_after_refusal: 0,
            refused: false,
        },
        FakeClock::new(),
        rig.config,
    )
}

/// A `421` while the flow waits out a leave ends the leave, as the server's
/// close does: one pump, no wait run out, the link closed, `CtoA 14` alone,
/// character select — and the redirect is not followed (no join, no second
/// connect).
#[test]
fn a_redirect_during_a_leave_ends_the_leave() {
    let mut rig = Rig::new();
    rig.game.ignore_leave = true;
    let mut flow = build(rig, Some(GameUpdate::Redirect(next_instance())), None);
    sign_in_wire(&mut flow);
    flow.play(0).expect("play");
    assert_eq!(
        pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_))),
        FlowStage::InWorld(MAP)
    );
    let _ = flow.take_updates();

    flow.leave_world().expect("the world admits a leave");
    assert_eq!(flow.stage(), FlowStage::LeavingWorld);
    flow.pump(Duration::ZERO);
    assert_eq!(flow.stage(), FlowStage::CharSelect, "no wait run out");
    assert_eq!(flow.game.mock.disconnects, 1, "the link is closed");
    assert_eq!(flow.game.connect_calls, 1, "the redirect is not followed");
    assert_eq!(
        flow.auth.flushes.last().map(Vec::as_slice),
        Some(&[14][..]),
        "offline status alone"
    );
    assert!(
        !flow
            .take_updates()
            .iter()
            .any(|u| matches!(u, FlowUpdate::GameJoin(_))),
        "no join announced"
    );
}

/// A redirect whose next connect fails ends at the login screen with the
/// connect's failure, and the pass that saw the `421` reads nothing more
/// from the torn-down link.
#[test]
fn a_failed_redirect_connect_stops_the_pump() {
    let next_map = MapEntry {
        map_file_id: 292_251,
        spawn: [0.5, -6157.0],
        plane: 2,
    };
    let mut rig = Rig::new();
    rig.game.redirect = Some(MockRedirect {
        to: next_instance(),
        map: next_map,
    });
    let mut flow = build(rig, None, Some(2));
    sign_in_wire(&mut flow);
    flow.play(0).expect("play");
    let stage = pump_until(&mut flow, |s| matches!(s, FlowStage::Login { .. }));
    assert_eq!(
        failure(stage),
        Some(FlowFailure::GameIo(GameIoError::Connect))
    );
    assert_eq!(
        flow.game.connect_calls, 2,
        "the redirect's connect was tried"
    );
    assert_eq!(flow.game.mock.leaves, 1, "CtoS 8 on the old link");
    assert_eq!(flow.game.polls_after_refusal, 0, "the pump returned");
}

/// The offline world map's travel: `CtoS 177` answered with a `421` to the
/// order's mission, and refused when the mock was given no travel answer.
/// Fails when the template's `map_id` is kept.
#[test]
fn the_mock_answers_a_travel_with_a_redirect_to_its_mission() {
    use crate::game_order::GameOrder;
    use crate::inventory::ItemOrder;

    /// Kaineng Center (the port list's Chapter 2 port).
    const PORT: u16 = 194;
    let order = ItemOrder::Game(GameOrder::TravelMission {
        mission: PORT,
        territory: 2,
        district: 0,
        language: 0,
        flag: 1,
    });
    let mut refusing = MockGame::new(Rig::new().game);
    assert_eq!(refusing.send_item(order), Err(GameIoError::Refused));

    let mut mock = MockGame::new(Rig::new().game).with_travel(MockRedirect {
        to: next_instance(),
        map: MAP,
    });
    mock.send_item(order).expect("answered");
    let Ok(Some(GameUpdate::Redirect(to))) = mock.poll(Duration::ZERO) else {
        panic!("a 421");
    };
    assert_eq!(to.map_id, u32::from(PORT));
    assert_eq!(to.server, next_instance().server, "TEST-NET only");
}

fn sign_in_wire(flow: &mut WireFlow) {
    flow.sign_in(login(), Password::new(PASSWORD.to_owned()))
        .expect("the login screen admits a sign-in");
    assert_eq!(
        pump_until(flow, |s| s == FlowStage::CharSelect),
        FlowStage::CharSelect
    );
}
