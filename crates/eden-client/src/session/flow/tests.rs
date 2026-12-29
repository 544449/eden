//! The flow end to end over the mocks: no socket, no clock but a fake one.
//!
//! Names and passwords here are invented; the redaction tests check that none
//! of them reaches a `Debug` rendering.

use std::fmt::Write as _;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eden_core::{Classify, OtpCode, Password};
use eden_portal::{AccountAlias, AuthType, Clock, LoginName, PortalError};

use super::mock::{
    MockAuthScript, MockAuthServer, MockCharacter, MockGame, MockGameScript, MockPortal,
    MockPortalScript, mock_link_config,
};
use super::{
    AuthTransport, Flow, FlowError, FlowFailure, FlowStage, FlowUpdate, GAME_LEAVE_WAIT,
    GameIoError, LinkConfigSource, LinkIoError, MapEntry, Received, TERRITORY_KEEP,
};
use crate::session::{DeleteOutcome, HostNameError, LinkConfigError, Session};
use crate::world::StallNotice;

/// The sends a wrapping [`GameTransport`](crate::session::flow::GameTransport)
/// passes on to its `mock` field.
macro_rules! forward_sends {
    () => {
        fn send_stall_notice(
            &mut self,
            notice: crate::world::StallNotice,
        ) -> Result<(), crate::session::flow::GameIoError> {
            self.mock.send_stall_notice(notice)
        }

        fn send_chat(
            &mut self,
            agent: u32,
            text: &[u16],
        ) -> Result<(), crate::session::flow::GameIoError> {
            self.mock.send_chat(agent, text)
        }

        fn send_party(
            &mut self,
            command: crate::session::flow::PartyCommand,
        ) -> Result<(), crate::session::flow::GameIoError> {
            self.mock.send_party(command)
        }

        fn send_skill(
            &mut self,
            command: crate::skillbar::SkillbarCommand,
        ) -> Result<(), crate::session::flow::GameIoError> {
            self.mock.send_skill(command)
        }
    };
}

mod account_mock;
mod add_key;
mod create_live;
mod create_offline;
mod link_loss;
mod own_summary;
mod prefs_flush;
mod prefs_windows;
mod reconnect;
mod reconnect_persist;
mod redirect_edges;

/// A world message, as the world module's type will be: opaque here.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Agent(u32);

type TestFlow = Flow<MockPortal, MockAuthServer, MockGame<Agent>, FakeClock>;

/// The mock account server as a real link: it keeps every default of
/// [`AuthTransport`], so it does not create offline.
#[derive(Debug)]
struct RealAuth(MockAuthServer);

impl AuthTransport for RealAuth {
    fn connect(&mut self) -> Result<(), LinkIoError> {
        self.0.connect()
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), LinkIoError> {
        self.0.send(bytes)
    }

    fn disable_nagling(&mut self) {
        self.0.disable_nagling();
    }

    fn receive(&mut self, wait: Duration) -> Result<Received, LinkIoError> {
        self.0.receive(wait)
    }

    fn disconnect(&mut self) {
        self.0.disconnect();
    }
}

#[derive(Clone, Debug)]
struct FakeClock(Arc<Mutex<Instant>>);

impl FakeClock {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(Instant::now())))
    }

    fn advance(&self, by: Duration) {
        let mut now = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *now = now
            .checked_add(by)
            .expect("a test clock stays representable");
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Instant {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn sleep(&self, duration: Duration) {
        self.advance(duration);
    }
}

const PASSWORD: &str = "correct horse";
const OTP: &str = "314159";
const MAP: MapEntry = MapEntry {
    map_file_id: 214_476,
    spawn: [-8329.79, 14504.88],
    plane: 0,
};

fn roster() -> Vec<MockCharacter> {
    vec![
        MockCharacter::plain("Test Alpha", 449),
        MockCharacter::plain("Test Beta", 4),
    ]
}

struct Rig {
    portal: MockPortalScript,
    auth: MockAuthScript,
    game: MockGameScript<Agent>,
    config: LinkConfigSource,
    /// Every zone's kind; without it every zone counts as an outpost.
    zones: Option<crate::instance::ZoneKinds>,
}

impl Rig {
    /// [`Self::new`] with every zone explorable, whose loss leaves something
    /// to reconnect to.
    fn explorable() -> Self {
        Self {
            zones: Some(crate::instance::ZoneKinds::new(vec![2; 4096])),
            ..Self::new()
        }
    }

    fn new() -> Self {
        Self {
            portal: MockPortalScript {
                password: PASSWORD.to_owned(),
                otp: None,
                game_accounts: 1,
            },
            auth: MockAuthScript {
                roster: roster(),
                ..MockAuthScript::default()
            },
            game: MockGameScript {
                map: MAP,
                world: vec![Agent(1), Agent(2)],
                close_after_world: false,
                refuse_connect: false,
                ignore_leave: false,
                redirect: None,
                error_redirect: None,
            },
            config: Box::new(|| Ok(mock_link_config())),
            zones: None,
        }
    }

    fn build(self) -> (TestFlow, FakeClock) {
        let clock = FakeClock::new();
        let flow = Flow::new(
            MockPortal::new(self.portal),
            MockAuthServer::new(self.auth),
            MockGame::new(self.game),
            clock.clone(),
            self.config,
        );
        let flow = match self.zones {
            Some(zones) => flow.with_zone_kinds(zones),
            None => flow,
        };
        (flow, clock)
    }
}

fn login() -> LoginName {
    LoginName::new("someone@example.invalid".to_owned())
}

fn sign_in(flow: &mut TestFlow, password: &str) {
    flow.sign_in(login(), Password::new(password.to_owned()))
        .expect("the login screen admits a sign-in");
}

/// Pumps until `done` holds, at most 64 times.
fn pump_until<A: AuthTransport, G: crate::session::flow::GameTransport>(
    flow: &mut Flow<MockPortal, A, G, FakeClock>,
    done: impl Fn(FlowStage) -> bool,
) -> FlowStage {
    for _ in 0..64 {
        if done(flow.stage()) {
            break;
        }
        flow.pump(Duration::ZERO);
    }
    flow.stage()
}

fn at_char_select() -> TestFlow {
    let (mut flow, _) = Rig::new().build();
    sign_in(&mut flow, PASSWORD);
    assert_eq!(
        pump_until(&mut flow, |s| s == FlowStage::CharSelect),
        FlowStage::CharSelect
    );
    flow
}

fn failure(stage: FlowStage) -> Option<FlowFailure> {
    match stage {
        FlowStage::Login { failure } => failure,
        _ => None,
    }
}

// --- the headline -----------------------------------------------------------

/// Login → portal → auth → char select (the server's roster) → Play → redirect
/// → game → map → world messages, with no socket.
#[test]
fn the_flow_runs_from_the_login_screen_to_the_map_offline() {
    let (mut flow, _) = Rig::new().build();
    sign_in(&mut flow, PASSWORD);
    assert_eq!(flow.stage(), FlowStage::Connecting);

    assert_eq!(
        pump_until(&mut flow, |s| s == FlowStage::CharSelect),
        FlowStage::CharSelect
    );
    let roster = flow.roster().expect("the login delivered a roster");
    assert_eq!(roster.characters().len(), 2);
    assert_eq!(roster.characters()[1].last_outpost, 4);

    flow.play(1).expect("character select admits a play");
    assert_eq!(flow.stage(), FlowStage::Joining);
    let stage = pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_)));
    assert_eq!(stage, FlowStage::InWorld(MAP));

    let updates = flow.take_updates();
    let worlds: Vec<&Agent> = updates
        .iter()
        .filter_map(|u| match u {
            FlowUpdate::World(agent) => Some(agent),
            _ => None,
        })
        .collect();
    assert_eq!(
        worlds,
        [&Agent(1), &Agent(2)],
        "world messages pass through in order"
    );
    assert!(
        updates
            .iter()
            .any(|u| matches!(u, FlowUpdate::Roster(r) if r.characters().len() == 2)),
        "the screens got the roster"
    );
}

/// The next login tells the language of the last change, whether it was made
/// on the last link or at the login screen.
#[test]
fn the_next_login_tells_the_language_chosen_last() {
    let mut flow = at_char_select();
    flow.set_language(4);
    assert_eq!(flow.auth.flushes.last(), Some(&vec![22]));
    // 7 (Simplified Chinese) is never told: the 4 stands.
    for (chosen, first) in [(4, vec![1, 2, 22]), (7, vec![1, 2, 22]), (0, vec![1, 2])] {
        flow.sign_out();
        assert!(matches!(flow.stage(), FlowStage::Login { .. }));
        flow.set_language(chosen);
        let before = flow.auth.flushes.len();
        sign_in(&mut flow, PASSWORD);
        pump_until(&mut flow, |s| s == FlowStage::CharSelect);
        assert_eq!(flow.stage(), FlowStage::CharSelect);
        assert_eq!(flow.auth.flushes.get(before), Some(&first), "{chosen}");
    }
}

/// The login's roster is followed by the account's current character as a
/// slot: the login's `AtoC 17` current `Guid` matched to the `AtoC 7` record
/// with that `Guid` (here slot 1), never slot 0 by default.
///
/// Fails when `current_slot` is always `None`.
#[test]
fn the_login_names_the_current_character_after_the_roster() {
    let mut rig = Rig::new();
    rig.auth.current = 1;
    let (mut flow, _) = rig.build();
    sign_in(&mut flow, PASSWORD);
    assert_eq!(
        pump_until(&mut flow, |s| s == FlowStage::CharSelect),
        FlowStage::CharSelect
    );
    let updates = flow.take_updates();
    let roster = updates
        .iter()
        .position(|u| matches!(u, FlowUpdate::Roster(_)))
        .expect("the roster");
    assert!(
        matches!(
            updates.get(roster + 1),
            Some(FlowUpdate::CurrentCharacter(Some(1)))
        ),
        "{:?}",
        updates.get(roster + 1)
    );
}

/// The join is announced before the game link connects — the loading
/// screen's cue — with the map and the server's address, and its `Debug`
/// prints the map only.
#[test]
fn the_game_join_is_announced_before_the_map_with_the_address() {
    let mut flow = at_char_select();
    let _ = flow.take_updates();
    flow.play(1).expect("play");
    pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_)));
    let updates = flow.take_updates();
    let join = updates
        .iter()
        .position(|u| matches!(u, FlowUpdate::GameJoin(_)));
    let world = updates
        .iter()
        .position(|u| matches!(u, FlowUpdate::Stage(FlowStage::InWorld(_))));
    assert!(join < world && join.is_some(), "{updates:?}");
    let Some(FlowUpdate::GameJoin(info)) = join.and_then(|i| updates.get(i)) else {
        unreachable!("found above")
    };
    // The mock's `AtoC 9` (TEST-NET-1): a pin of its bytes, not a host.
    assert_eq!((info.map_id, info.server), (4, Some([192, 0, 2, 1])));
    assert!(!format!("{info:?}").contains("192"));
}

/// `StoC 421` in the world: `CtoS 8` on the old
/// link, the join announced with the redirect's map and address, the next
/// instance joined with no account-link message (no second `CtoA 41`), and
/// the world entered again at the new instance's map.
#[test]
fn a_redirect_joins_the_next_instance_without_the_account_link() {
    use std::net::SocketAddrV4;

    use super::GameRedirect;
    use super::mock::MockRedirect;

    /// The next instance's `EMission` (invented).
    const NEXT_MAP_ID: u32 = 77;
    /// TEST-NET-2: the mock never dials it.
    const NEXT: [u8; 4] = [198, 51, 100, 7];
    /// An invented port.
    const PORT: u16 = 6112;
    let next_map = MapEntry {
        map_file_id: 292_251,
        spawn: [0.5, -6157.0],
        plane: 2,
    };
    let mut rig = Rig::new();
    rig.game.redirect = Some(MockRedirect {
        to: GameRedirect {
            map_token: 0x0102_0304,
            map_id: NEXT_MAP_ID,
            mission_map: 1,
            territory: TERRITORY_KEEP.cast_unsigned(),
            server: Some(SocketAddrV4::new(NEXT.into(), PORT)),
            player_token: 0x0506_0708,
        },
        map: next_map,
    });
    let (mut flow, _) = rig.build();
    sign_in(&mut flow, PASSWORD);
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    flow.play(1).expect("play");
    pump_until(&mut flow, |s| s == FlowStage::InWorld(next_map));
    assert_eq!(flow.stage(), FlowStage::InWorld(next_map));
    assert_eq!(flow.game.leaves, 1, "CtoS 8 on the old link");
    assert_eq!(flow.game.connects, 2, "the next instance joined");
    assert_eq!(flow.game.joined_map_id, Some(NEXT_MAP_ID));
    let forty_ones = flow
        .auth
        .flushes
        .iter()
        .flatten()
        .filter(|&&o| o == 41)
        .count();
    assert_eq!(
        forty_ones, 1,
        "only the Play's CtoA 41: {:?}",
        flow.auth.flushes
    );

    let updates = flow.take_updates();
    let stages: Vec<FlowStage> = updates
        .iter()
        .filter_map(|u| match u {
            FlowUpdate::Stage(s) => Some(*s),
            _ => None,
        })
        .collect();
    assert_eq!(
        stages[stages.len() - 3..],
        [
            FlowStage::InWorld(MAP),
            FlowStage::Joining,
            FlowStage::InWorld(next_map)
        ]
    );
    let joins: Vec<_> = updates
        .iter()
        .filter_map(|u| match u {
            FlowUpdate::GameJoin(j) => Some((j.map_id, j.server)),
            _ => None,
        })
        .collect();
    assert_eq!(
        joins,
        [(4, Some([192, 0, 2, 1])), (NEXT_MAP_ID, Some(NEXT))]
    );
    // The second instance's world messages still flow.
    assert!(
        updates
            .iter()
            .rev()
            .take_while(|u| !matches!(u, FlowUpdate::Stage(FlowStage::Joining)))
            .any(|u| matches!(u, FlowUpdate::World(Agent(1))))
    );
}

/// A redirect's handoff is `AtoC 9`'s shape field for field; a non-IPv4
/// address gives no socket (the connect then fails, never dials); `Debug`
/// prints the map, never a token or the address.
#[test]
fn a_redirects_handoff_and_debug() {
    use std::net::SocketAddrV4;

    use super::GameRedirect;

    /// Invented tokens, printed in decimal and hex by nothing.
    const TOKENS: (u32, u32) = (0x0A0B_0C0D, 0x0E0F_1011);
    /// TEST-NET-3.
    const AT: [u8; 4] = [203, 0, 113, 9];
    /// An invented port.
    const PORT: u16 = 9112;
    let to = GameRedirect {
        map_token: TOKENS.0,
        map_id: 5,
        mission_map: 0,
        territory: TERRITORY_KEEP.cast_unsigned(),
        server: Some(SocketAddrV4::new(AT.into(), PORT)),
        player_token: TOKENS.1,
    };
    let h = to.handoff();
    assert_eq!(
        (h.trans, h.map_token, h.map_id, h.player_token),
        (0, TOKENS.0, 5, TOKENS.1)
    );
    assert_eq!(h.address.socket_addr(), to.server);
    let none = GameRedirect { server: None, ..to }.handoff();
    assert_eq!(none.address.socket_addr(), None);
    let printed = format!("{to:?} {:?}", super::GameUpdate::<u8>::Redirect(to));
    for secret in [
        TOKENS.0.to_string(),
        format!("{:x}", TOKENS.0),
        TOKENS.1.to_string(),
        format!("{:x}", TOKENS.1),
        "203".to_owned(),
        PORT.to_string(),
    ] {
        assert!(!printed.contains(&secret), "{secret} in {printed}");
    }
}

/// The world view's stall notices reach the game link in the world and
/// nowhere else; the composition root is their only sender.
#[test]
fn stall_notices_go_out_on_the_game_link_in_the_world_only() {
    let mut flow = at_char_select();
    assert_eq!(
        flow.send_stall_notice(StallNotice::Stalled),
        Err(FlowError::OutOfOrder {
            what: "a stall notice"
        })
    );
    flow.play(0).expect("play");
    pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_)));
    flow.send_stall_notice(StallNotice::Stalled)
        .expect("in the world");
    flow.send_stall_notice(StallNotice::Resumed)
        .expect("in the world");
    assert_eq!(
        flow.game.stall_notices,
        [StallNotice::Stalled, StallNotice::Resumed]
    );
    flow.sign_out();
    assert!(flow.send_stall_notice(StallNotice::Stalled).is_err());
    assert_eq!(flow.game.stall_notices.len(), 2);
}

/// A chat line goes out on the game link in the world only; one the link
/// refuses (past the wire bound) is an error that leaves the world up.
#[test]
fn chat_lines_go_out_on_the_game_link_in_the_world_only() {
    use super::mock::ChatSent;
    const REFUSED: FlowError = FlowError::OutOfOrder {
        what: "a chat message",
    };
    let line = [0x21, 0x41, 0x42];
    let mut flow = at_char_select();
    assert_eq!(flow.send_chat(0, &line), Err(REFUSED));
    flow.play(0).expect("play");
    pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_)));
    flow.send_chat(7, &line).expect("in the world");
    assert_eq!(flow.send_chat(0, &[0x41; 0x8a]), Err(REFUSED));
    assert!(matches!(flow.stage(), FlowStage::InWorld(_)), "still up");
    assert_eq!(flow.game.chat_sends, [ChatSent { agent: 7, units: 3 }]);
    flow.sign_out();
    assert_eq!(flow.send_chat(0, &line), Err(REFUSED));
    assert_eq!(flow.game.chat_sends.len(), 1);
}

/// The transaction counter over two auth sessions of one process: session 1
/// logs in (1), builds char select (2) and plays its current character (`41` on
/// 3); session 2 logs in (4), builds char select (5) and plays another
/// character (`10` on 6). What it pins is the rule: the counter survives the
/// reconnect.
#[test]
fn transaction_ids_continue_across_sessions() {
    let (mut flow, _) = Rig::new().build();
    sign_in(&mut flow, PASSWORD);
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    flow.char_select_shown();
    flow.play(0).expect("play the current character");
    pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_)));
    flow.sign_out();

    sign_in(&mut flow, PASSWORD);
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    flow.char_select_shown();
    flow.play(1).expect("play another character");
    pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_)));

    assert_eq!(
        flow.auth.transactions,
        [
            (56, 1),
            (53, 2),
            (41, 3),
            (56, 4),
            (53, 5),
            (10, 6),
            (41, 7)
        ],
    );
    assert!(
        flow.auth.violations.is_empty(),
        "{:?}",
        flow.auth.violations
    );
}

#[test]
fn the_handoff_carries_the_account_and_the_played_characters_guids() {
    let mut flow = at_char_select();
    flow.play(1).expect("play");
    for _ in 0..8 {
        flow.pump(Duration::ZERO);
        if let Some(handoff) = flow.session.as_ref().and_then(Session::game_handoff) {
            assert_eq!(handoff.account_guid, super::mock::MOCK_ACCOUNT_GUID);
            assert_eq!(handoff.character_guid, MockAuthServer::character_guid(1));
            assert_eq!(handoff.redirect.map_id, 4);
            return;
        }
    }
    panic!("no handoff after AtoC 9");
}

// --- error paths ------------------------------------------------------------

#[test]
fn a_bad_password_returns_to_the_login_screen_with_the_portals_code() {
    let (mut flow, _) = Rig::new().build();
    sign_in(&mut flow, "wrong");
    let failure = failure(flow.stage()).expect("a failure on the login screen");
    assert!(matches!(
        failure,
        FlowFailure::Portal(PortalError::Refused { .. })
    ));
    assert_eq!(failure.code(), Some("EDEN-3201"));
    assert!(flow.roster().is_none());
    assert_eq!(
        flow.auth.connects, 0,
        "no auth connect after a refused portal"
    );

    // And the screen can try again.
    sign_in(&mut flow, PASSWORD);
    assert_eq!(
        pump_until(&mut flow, |s| s == FlowStage::CharSelect),
        FlowStage::CharSelect
    );
}

/// A rejected code ends the attempt at the login screen
/// with the portal's refusal, as the client does; signing in again asks again
/// and the right code signs in. The fixture's wrong code is one digit off the
/// right one, so only the check separates them. Fails when the prompt is kept.
#[test]
fn a_rejected_code_ends_the_attempt_and_a_new_sign_in_asks_again() {
    let mut rig = Rig::new();
    rig.portal.otp = Some(OTP.to_owned());
    let (mut flow, _) = rig.build();
    sign_in(&mut flow, PASSWORD);
    assert_eq!(
        flow.stage(),
        FlowStage::SecondFactor {
            method: AuthType::Totp
        }
    );

    let mut wrong = OTP.to_owned();
    let last = if wrong.ends_with('0') { "1" } else { "0" };
    wrong.replace_range(wrong.len() - 1.., last);
    flow.submit_second_factor(OtpCode::new(wrong), true)
        .expect("the prompt admits a code");
    let FlowStage::Login {
        failure: Some(failure),
    } = flow.stage()
    else {
        panic!("EDEN-3205 ends the attempt: {:?}", flow.stage());
    };
    assert_eq!(failure.code(), Some("EDEN-3205"));
    assert!(failure.on_second_factor());
    assert!(
        flow.submit_second_factor(OtpCode::new(OTP.to_owned()), true)
            .is_err(),
        "no prompt is left to take a code"
    );

    sign_in(&mut flow, PASSWORD);
    assert_eq!(
        flow.stage(),
        FlowStage::SecondFactor {
            method: AuthType::Totp
        }
    );
    flow.submit_second_factor(OtpCode::new(OTP.to_owned()), true)
        .expect("the prompt admits the code");
    assert_eq!(flow.stage(), FlowStage::Connecting);
    assert_eq!(
        pump_until(&mut flow, |s| s == FlowStage::CharSelect),
        FlowStage::CharSelect
    );
}

#[test]
fn several_game_accounts_offer_the_chooser() {
    let mut rig = Rig::new();
    rig.portal.game_accounts = 2;
    let (mut flow, _) = rig.build();
    sign_in(&mut flow, PASSWORD);
    assert_eq!(flow.stage(), FlowStage::ChooseAccount { count: 2 });
    // The chooser's rows come just before its stage, in the
    // portal's order, and print redacted. Fails when `on_portal` does not push
    // the update.
    let updates = flow.take_updates();
    let at = updates
        .iter()
        .position(|u| matches!(u, FlowUpdate::GameAccounts(_)))
        .expect("the rows");
    let Some(FlowUpdate::GameAccounts(rows)) = updates.get(at) else {
        unreachable!("found above");
    };
    let names: Vec<&str> = rows.iter().map(AccountAlias::as_str_for_chooser).collect();
    assert_eq!(names, ["Eden Account 2", "Eden Account 1"]);
    assert!(matches!(
        updates.get(at + 1),
        Some(FlowUpdate::Stage(FlowStage::ChooseAccount { count: 2 }))
    ));
    assert!(!format!("{updates:?}").contains("Eden Account"), "redacted");
    flow.choose_account(1).expect("the chooser admits a pick");
    assert_eq!(
        pump_until(&mut flow, |s| s == FlowStage::CharSelect),
        FlowStage::CharSelect
    );
}

#[test]
fn cancelling_a_prompt_returns_to_the_login_screen() {
    let mut rig = Rig::new();
    rig.portal.otp = Some(OTP.to_owned());
    let (mut flow, _) = rig.build();
    sign_in(&mut flow, PASSWORD);
    flow.cancel();
    assert_eq!(flow.stage(), FlowStage::Login { failure: None });
}

#[test]
fn an_auth_disconnect_returns_to_the_login_screen() {
    let mut rig = Rig::new();
    rig.auth.close_after_login = true;
    let (mut flow, _) = rig.build();
    sign_in(&mut flow, PASSWORD);
    let stage = pump_until(&mut flow, |s| matches!(s, FlowStage::Login { .. }));
    assert_eq!(failure(stage), Some(FlowFailure::AuthDisconnected));
    assert!(flow.roster().is_none(), "the session is gone with its link");
    assert!(
        flow.take_updates()
            .iter()
            .any(|u| matches!(u, FlowUpdate::Stage(FlowStage::CharSelect))),
        "the roster had arrived before the close"
    );
}

#[test]
fn a_refused_account_login_carries_its_enet_error() {
    let mut rig = Rig::new();
    rig.auth.login_error = Some(7);
    let (mut flow, _) = rig.build();
    sign_in(&mut flow, PASSWORD);
    let stage = pump_until(&mut flow, |s| matches!(s, FlowStage::Login { .. }));
    assert_eq!(failure(stage), Some(FlowFailure::LoginRefused { error: 7 }));
}

/// A refused Play, whether the select's `AtoC 3`, the town request's or the
/// guild hall request's: back at character select with the net error (never
/// the login screen or an endless loading screen), the account link kept, and
/// the next Play goes out.
///
/// Fails when `play_refused` is not taken (the login screen).
#[test]
fn a_refused_play_returns_to_character_select() {
    // Slot 0 is the account's current character and plays with no select at
    // all, so the refused select takes slot 1.
    for (select_error, instance_error, has_guild, slot, code) in [
        (Some(9), None, false, 1, 9),
        (None, Some(5), false, 0, 5),
        (None, Some(5), true, 0, 5),
    ] {
        let case = format!("slot {slot}, guild {has_guild}, error {code}");
        let mut rig = Rig::new();
        rig.auth.select_error = select_error;
        rig.auth.instance_error = instance_error;
        rig.auth.roster[0].has_guild = has_guild;
        let (mut flow, _) = rig.build();
        sign_in(&mut flow, PASSWORD);
        pump_until(&mut flow, |s| s == FlowStage::CharSelect);
        let _ = flow.take_updates();
        flow.play(slot).expect("play");
        assert_eq!(flow.stage(), FlowStage::Joining, "{case}");
        let stage = pump_until(&mut flow, |s| s != FlowStage::Joining);
        assert_eq!(stage, FlowStage::CharSelect, "{case}");
        let updates = flow.take_updates();
        assert!(
            updates
                .iter()
                .any(|u| matches!(u, FlowUpdate::PlayRefused { error, .. } if *error == code)),
            "the screens get the error: {case}"
        );
        flow.play(slot)
            .expect("character select admits the next play");
        assert_eq!(flow.stage(), FlowStage::Joining, "{case}");
    }
}

/// A character whose summary names its guild's hall plays there: `CtoA 14`
/// and `37` in one write, then the hall's join; the next one, of the same
/// guild but last in a town, asks for the town with `41`.
///
/// Fails (`41`) when `request_instance` has no hall arm.
#[test]
fn a_character_last_in_its_guild_hall_plays_there() {
    use super::mock::MOCK_GUILD_HALL_MAP;
    let mut rig = Rig::new();
    rig.auth.roster[0].has_guild = true;
    let (mut flow, _) = rig.build();
    sign_in(&mut flow, PASSWORD);
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    flow.play(0).expect("play");
    assert_eq!(
        flow.auth.flushes.last().map(Vec::as_slice),
        Some(&[14, 37][..])
    );
    let [(words, guild)] = flow.auth.guild_hall_requests[..] else {
        panic!("one request");
    };
    assert_eq!(words[..3], [2, 0, 0]);
    assert_eq!(guild, eden_account::msg::Guid::new([0x77; 16]));
    pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_)));
    assert_eq!(flow.game.joined_map_id, Some(MOCK_GUILD_HALL_MAP));

    let mut rig = Rig::new();
    rig.auth.roster[0].has_guild = false;
    let (mut flow, _) = rig.build();
    sign_in(&mut flow, PASSWORD);
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    flow.play(0).expect("play");
    assert_eq!(
        flow.auth.flushes.last().map(Vec::as_slice),
        Some(&[14, 41][..])
    );
    assert_eq!(flow.auth.guild_hall_requests.len(), 0, "a town");
}

#[test]
fn an_empty_roster_is_character_select_with_nothing_to_play() {
    let mut rig = Rig::new();
    rig.auth.roster.clear();
    let (mut flow, _) = rig.build();
    sign_in(&mut flow, PASSWORD);
    assert_eq!(
        pump_until(&mut flow, |s| s == FlowStage::CharSelect),
        FlowStage::CharSelect
    );
    assert_eq!(flow.roster().map(|r| r.characters().len()), Some(0));
    assert_eq!(
        flow.play(0),
        Err(FlowError::NoSuchCharacter { index: 0, count: 0 })
    );
    assert_eq!(flow.stage(), FlowStage::CharSelect, "nothing changed");
}

#[test]
fn a_game_server_that_refuses_the_join_returns_to_the_login_screen() {
    let mut rig = Rig::new();
    rig.game.refuse_connect = true;
    let (mut flow, _) = rig.build();
    sign_in(&mut flow, PASSWORD);
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    flow.play(0).expect("play");
    let stage = pump_until(&mut flow, |s| matches!(s, FlowStage::Login { .. }));
    assert_eq!(
        failure(stage),
        Some(FlowFailure::GameIo(GameIoError::Connect))
    );
}

#[test]
fn a_live_configuration_that_cannot_be_assembled_stops_before_any_connect() {
    let mut rig = Rig::new();
    rig.config = Box::new(|| Err(LinkConfigError::HostName(HostNameError::UserName)));
    let (mut flow, _) = rig.build();
    sign_in(&mut flow, PASSWORD);
    assert_eq!(failure(flow.stage()), Some(FlowFailure::LinkConfig));
    assert_eq!(flow.auth.connects, 0);
}

// --- character select -------------------------------------------------------

#[test]
fn a_delete_shrinks_the_roster_and_returns_to_character_select() {
    let mut flow = at_char_select();
    let _ = flow.take_updates();
    flow.delete(0).expect("character select admits a delete");
    assert_eq!(flow.stage(), FlowStage::Deleting);
    assert_eq!(
        pump_until(&mut flow, |s| s == FlowStage::CharSelect),
        FlowStage::CharSelect
    );
    assert_eq!(flow.roster().map(|r| r.characters().len()), Some(1));
    let updates = flow.take_updates();
    assert!(
        updates
            .iter()
            .any(|u| matches!(u, FlowUpdate::Deleted(DeleteOutcome::Deleted { index: 0 })))
    );
    assert!(
        updates
            .iter()
            .any(|u| matches!(u, FlowUpdate::Roster(r) if r.characters().len() == 1))
    );
}

#[test]
fn a_refused_delete_changes_nothing() {
    let mut rig = Rig::new();
    rig.auth.delete_error = 17;
    let (mut flow, _) = rig.build();
    sign_in(&mut flow, PASSWORD);
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    flow.delete(1).expect("delete");
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    assert_eq!(flow.roster().map(|r| r.characters().len()), Some(2));
    assert!(
        flow.take_updates()
            .iter()
            .any(|u| matches!(u, FlowUpdate::Deleted(DeleteOutcome::Refused { error: 17 })))
    );
}

/// The client's "Character Select" from the world: `CtoS 8`, and on the
/// server's close the game link closed, `CtoA 14 {0}` alone, the account link
/// kept (no reconnect, no `13`), the roster unchanged; then an ordinary Play
/// again.
#[test]
fn leaving_the_world_returns_to_character_select_on_the_same_link() {
    let mut flow = at_char_select();
    flow.play(0).expect("play");
    pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_)));
    let _ = flow.take_updates();
    let flushes = flow.auth.flushes.len();

    flow.leave_world().expect("the world admits a leave");
    assert_eq!(flow.stage(), FlowStage::LeavingWorld);
    assert_eq!(flow.game.leaves, 1, "CtoS 8 is out");
    assert_eq!(flow.game.disconnects, 0, "the server closes first");
    assert_eq!(
        flow.auth.flushes.len(),
        flushes,
        "nothing on the account link yet"
    );
    assert_eq!(
        flow.leave_world(),
        Err(FlowError::OutOfOrder {
            what: "a world leave"
        }),
        "one leave at a time"
    );

    assert_eq!(
        pump_until(&mut flow, |s| s == FlowStage::CharSelect),
        FlowStage::CharSelect
    );
    assert_eq!(flow.game.disconnects, 1, "the game link is closed");
    assert_eq!(
        flow.auth.flushes.last().map(Vec::as_slice),
        Some(&[14][..]),
        "offline status alone: no goodbye"
    );
    assert_eq!(flow.auth.connects, 1, "the account link stays up");
    assert_eq!(flow.roster().map(|r| r.characters().len()), Some(2));
    let stages: Vec<FlowStage> = flow
        .take_updates()
        .into_iter()
        .filter_map(|u| match u {
            FlowUpdate::Stage(stage) => Some(stage),
            _ => None,
        })
        .collect();
    assert_eq!(stages, [FlowStage::LeavingWorld, FlowStage::CharSelect]);
    assert!(flow.send_stall_notice(StallNotice::Stalled).is_err());
    flow.pump(Duration::ZERO);
    assert_eq!(flow.stage(), FlowStage::CharSelect, "the link is healthy");

    flow.play(1).expect("character select admits a play again");
    assert_eq!(
        pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_))),
        FlowStage::InWorld(MAP)
    );
    assert_eq!(flow.game.connects, 2);
    assert_eq!(flow.game.joined_map_id, Some(4));
    assert!(
        flow.auth.violations.is_empty(),
        "{:?}",
        flow.auth.violations
    );
}

/// The guild hall while observing: `CtoA 37` alone on the account link, never
/// `CtoS 176`; its `AtoC 9` leaves the game link (`CtoS 8`) and joins the hall.
#[test]
fn an_observer_guild_hall_travel_requests_37_and_joins_the_hall() {
    use super::mock::MOCK_GUILD_HALL_MAP;
    let guild = eden_account::msg::Guid::new([0x5a; 16]);
    let mut flow = at_char_select();
    assert!(flow.redirect_guild_hall(guild).is_err(), "not in the world");
    flow.play(0).expect("play");
    pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_)));
    let _ = flow.take_updates();

    flow.redirect_guild_hall(guild)
        .expect("the world admits a redirect");
    assert_eq!(flow.auth.flushes.last().map(Vec::as_slice), Some(&[37][..]));
    // The territory: the current one, which the Play's `CtoA 41` set (0).
    assert_eq!(flow.auth.guild_hall_requests, [([2, 0, 0, 0], guild)]);
    assert_eq!(flow.game.leaves, 0, "nothing leaves before AtoC 9");
    pump_until(&mut flow, |s| s == FlowStage::Joining);
    assert_eq!(
        pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_))),
        FlowStage::InWorld(MAP)
    );
    assert_eq!(flow.game.leaves, 1, "CtoS 8 on the old link");
    assert_eq!(flow.game.connects, 2);
    assert_eq!(flow.game.joined_map_id, Some(MOCK_GUILD_HALL_MAP));
    assert_eq!(flow.auth.connects, 1, "the account link stays up");
    assert!(
        flow.auth.violations.is_empty(),
        "{:?}",
        flow.auth.violations
    );
}

/// A refused in-game redirect tells its error; the world stays and takes the
/// next one.
#[test]
fn a_refused_in_game_redirect_is_told_and_the_world_stays() {
    let mut flow = at_char_select();
    flow.play(0).expect("play");
    pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_)));
    let _ = flow.take_updates();
    flow.auth.refuse_instances(10);
    let guild = eden_account::msg::Guid::new([0x5a; 16]);
    for _ in 0..2 {
        flow.redirect_guild_hall(guild).expect("a redirect");
        for _ in 0..50 {
            flow.pump(Duration::ZERO);
        }
        assert_eq!(flow.stage(), FlowStage::InWorld(MAP));
        let updates = flow.take_updates();
        let told = updates.iter().filter(
            |u| matches!(u, FlowUpdate::RedirectRefused { error: 10, ask } if ask.guild_hall()),
        );
        assert_eq!(told.count(), 1);
    }
    assert_eq!(flow.game.leaves, 0, "the game link stays");
}

/// The observer's leave (the map select while observing): `CtoA 41` alone
/// on the account link; its `AtoC 9` leaves the game link (`CtoS 8`) and
/// joins the next instance — `Joining`, then `InWorld` — on the same
/// account link.
#[test]
fn an_in_game_redirect_requests_the_instance_and_joins_it() {
    use crate::maps::world_map::district::{District, TERRITORY_CURRENT};
    let mut flow = at_char_select();
    let to = District {
        mission: 248,
        territory: TERRITORY_CURRENT,
        language: u32::MAX,
        district: 0,
    };
    assert!(flow.redirect_mission(to).is_err(), "not in the world");
    flow.play(0).expect("play");
    pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_)));
    let _ = flow.take_updates();

    flow.redirect_mission(to)
        .expect("the world admits a redirect");
    assert_eq!(flow.auth.flushes.last().map(Vec::as_slice), Some(&[41][..]));
    assert_eq!(flow.game.leaves, 0, "nothing leaves before AtoC 9");
    pump_until(&mut flow, |s| s == FlowStage::Joining);
    assert_eq!(
        pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_))),
        FlowStage::InWorld(MAP)
    );
    assert_eq!(flow.game.leaves, 1, "CtoS 8 on the old link");
    assert_eq!(flow.game.connects, 2);
    assert_eq!(flow.game.joined_map_id, Some(248));
    assert_eq!(flow.auth.connects, 1, "the account link stays up");
    let updates = flow.take_updates();
    let stages: Vec<FlowStage> = updates
        .iter()
        .filter_map(|u| match u {
            FlowUpdate::Stage(stage) => Some(*stage),
            _ => None,
        })
        .collect();
    assert_eq!(stages, [FlowStage::Joining, FlowStage::InWorld(MAP)]);
    assert!(
        updates
            .iter()
            .any(|u| matches!(u, FlowUpdate::GameJoin(j) if j.map_id == 248))
    );
    assert!(
        flow.auth.violations.is_empty(),
        "{:?}",
        flow.auth.violations
    );
}

/// A `401 ErrorRedirect {mission}` while the first instance loads (no `405`
/// yet) is followed: `CtoA 41` alone on the account link, its `AtoC 9` leaves
/// the old game link (`CtoS 8`) and joins `mission`, which loads. Fails when
/// the flow's `ErrorRedirect` arm is dropped (no second `41`, no `InWorld`).
#[test]
fn an_error_redirect_during_the_load_travels_to_its_mission() {
    let mut rig = Rig::new();
    rig.game.error_redirect = Some(248);
    let (mut flow, _clock) = rig.build();
    sign_in(&mut flow, PASSWORD);
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    flow.play(0).expect("play");
    assert_eq!(
        pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_))),
        FlowStage::InWorld(MAP)
    );
    let flushes: Vec<&[u16]> = flow.auth.flushes.iter().map(Vec::as_slice).collect();
    assert_eq!(
        flushes.iter().filter(|f| f.contains(&41)).count(),
        2,
        "the Play's 41, then the redirect's: {flushes:?}"
    );
    assert_eq!(flow.auth.flushes.last().map(Vec::as_slice), Some(&[41][..]));
    assert_eq!(flow.game.leaves, 1, "CtoS 8 on the refused instance");
    assert_eq!(flow.game.connects, 2);
    assert_eq!(flow.game.joined_map_id, Some(248));
    assert_eq!(flow.auth.connects, 1, "the account link stays up");
    assert!(
        flow.auth.violations.is_empty(),
        "{:?}",
        flow.auth.violations
    );
}

/// A server that never closes after `CtoS 8`: the flow closes the link
/// itself after [`GAME_LEAVE_WAIT`] on its own clock, as retail's timer.
#[test]
fn a_leave_the_server_ignores_ends_after_the_wait() {
    // A pin, spelled on purpose: retail's leave timer is a 4.0 s timer.
    assert_eq!(GAME_LEAVE_WAIT, Duration::from_secs(4));
    let mut rig = Rig::new();
    rig.game.ignore_leave = true;
    let (mut flow, clock) = rig.build();
    sign_in(&mut flow, PASSWORD);
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    flow.play(0).expect("play");
    pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_)));

    flow.leave_world().expect("leave");
    clock.advance(
        GAME_LEAVE_WAIT
            .checked_sub(Duration::from_millis(1))
            .expect("a positive wait"),
    );
    flow.pump(Duration::ZERO);
    assert_eq!(flow.stage(), FlowStage::LeavingWorld, "still waiting");
    assert_eq!(flow.game.disconnects, 0);

    clock.advance(Duration::from_millis(1));
    flow.pump(Duration::ZERO);
    assert_eq!(flow.stage(), FlowStage::CharSelect);
    assert_eq!(flow.game.disconnects, 1);
    assert_eq!(flow.auth.flushes.last().map(Vec::as_slice), Some(&[14][..]));
}

/// Log Out, from character select and from the world: offline status and
/// disconnect in one write, the login screen, no roster; from the world
/// `CtoS 8` first and both links closed.
#[test]
fn signing_out_says_goodbye_and_returns_to_the_login_screen() {
    for in_world in [false, true] {
        let mut flow = at_char_select();
        if in_world {
            flow.play(0).expect("play");
            pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_)));
        }
        flow.sign_out();
        assert_eq!(
            flow.stage(),
            FlowStage::Login { failure: None },
            "in the world: {in_world}"
        );
        assert_eq!(
            flow.auth.flushes.last().map(Vec::as_slice),
            Some(&[14, 13][..]),
            "offline status, then disconnect, in one write; in the world: {in_world}"
        );
        assert_eq!(
            flow.auth.violations,
            <[&str; 0]>::default(),
            "in the world: {in_world}"
        );
        assert!(flow.roster().is_none(), "in the world: {in_world}");
        if in_world {
            assert_eq!(flow.game.leaves, 1, "CtoS 8 first");
            assert_eq!(flow.game.disconnects, 1);
            assert_eq!(
                flow.leave_world(),
                Err(FlowError::OutOfOrder {
                    what: "a world leave"
                })
            );
        }
    }
}

#[test]
fn calls_out_of_their_stage_are_refused_and_change_nothing() {
    let (mut flow, _) = Rig::new().build();
    assert_eq!(flow.play(0), Err(FlowError::OutOfOrder { what: "a play" }));
    assert_eq!(
        flow.delete(0),
        Err(FlowError::OutOfOrder { what: "a delete" })
    );
    assert!(
        flow.submit_second_factor(OtpCode::new(OTP.to_owned()), true)
            .is_err()
    );
    assert!(flow.choose_account(0).is_err());
    let mut flow = at_char_select();
    assert!(
        flow.sign_in(login(), Password::new(PASSWORD.to_owned()))
            .is_err()
    );
    let flushes = flow.auth.flushes.len();
    assert_eq!(
        flow.leave_world(),
        Err(FlowError::OutOfOrder {
            what: "a world leave"
        })
    );
    assert_eq!(flow.auth.flushes.len(), flushes, "nothing sent");
    assert_eq!(flow.stage(), FlowStage::CharSelect);
}

// --- the heartbeat ----------------------------------------------------------

#[test]
fn the_heartbeat_goes_out_when_the_drivers_clock_says_so() {
    let (mut flow, clock) = Rig::new().build();
    sign_in(&mut flow, PASSWORD);
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    flow.pump(Duration::ZERO);
    let pings = |flow: &TestFlow| flow.auth.seen.iter().filter(|&&op| op == 0).count();
    assert_eq!(pings(&flow), 1, "the one ping `AtoC 1` draws, then none");
    clock.advance(Duration::from_secs(121));
    flow.pump(Duration::ZERO);
    assert_eq!(flow.auth.seen.last(), Some(&0), "CtoA 0 Ping");
    assert_eq!(flow.stage(), FlowStage::CharSelect);
}

// --- personal data ----------------------------------------------------------

#[test]
fn nothing_the_flow_renders_carries_a_name_or_a_credential() {
    let mut rig = Rig::new();
    rig.portal.otp = Some(OTP.to_owned());
    let (mut flow, _) = rig.build();
    sign_in(&mut flow, PASSWORD);
    flow.submit_second_factor(OtpCode::new(OTP.to_owned()), true)
        .expect("code");
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    flow.play(1).expect("play");
    pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_)));

    let mut rendered = format!("{flow:?}");
    for update in flow.take_updates() {
        write!(rendered, "{update:?}").expect("a String takes a write");
    }
    // The handoff (AtoC 9's tokens and address) and the portal script's
    // sentinel credentials render redacted too.
    let handoff = flow.session.as_ref().and_then(Session::game_handoff);
    assert!(handoff.is_some(), "the play reached AtoC 9");
    write!(rendered, "{handoff:?}").expect("a String takes a write");
    let script = MockPortalScript {
        password: PASSWORD.to_owned(),
        otp: Some(OTP.to_owned()),
        game_accounts: 1,
    };
    write!(rendered, "{script:?}").expect("a String takes a write");
    for secret in [
        PASSWORD,
        OTP,
        "Test Alpha",
        "Test Beta",
        "someone@example.invalid",
        // The mock AtoC 9's map and player tokens, decimal and hex.
        "16842753",
        "1010001",
        "33685506",
        "2020002",
        // Its address: dotted, hex, and as a byte list.
        "192.0.2.1",
        "c0000201",
        "C0000201",
        "192, 0, 2, 1",
    ] {
        assert!(
            !rendered.contains(secret),
            "{secret:?} leaked into {rendered}"
        );
    }
}

#[test]
fn a_failure_renders_no_address_or_token() {
    for failure in [
        FlowFailure::AuthDisconnected,
        FlowFailure::LoginRefused { error: 7 },
        FlowFailure::HandoffIncomplete,
        FlowFailure::Portal(PortalError::NoGameAccount),
    ] {
        let text = format!("{failure} {failure:?}");
        assert!(!text.contains("192.0.2.1"), "{text}");
        if let FlowFailure::Portal(error) = failure {
            assert_eq!(failure.code(), Some(error.code()));
        }
    }
}

/// Playing a `PvP` character announces the join as prebuilt
/// (the prebuilt flag), which shows the Inventory's `PvP Equipment`
/// button. The login moves the cards into the pregame view, so the flag must
/// be read there. **Fails if** `current_is_pvp` reads the drained card list
/// again (always `false`).
#[test]
fn a_pvp_characters_join_is_prebuilt() {
    let mut rig = Rig::new();
    let mut pvp = MockCharacter::plain("Test Beta", 4);
    pvp.is_pvp = true;
    rig.auth.roster = vec![MockCharacter::plain("Test Alpha", 449), pvp];
    rig.auth.current = 1;
    let (mut flow, _) = rig.build();
    sign_in(&mut flow, PASSWORD);
    assert_eq!(
        pump_until(&mut flow, |s| s == FlowStage::CharSelect),
        FlowStage::CharSelect
    );
    let _ = flow.take_updates();
    flow.play(1).expect("play");
    pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_)));
    let join = flow.take_updates().into_iter().find_map(|u| match u {
        FlowUpdate::GameJoin(j) => Some(j),
        _ => None,
    });
    assert!(join.expect("a join").prebuilt, "the played card is PvP");
}

/// Edit Account's Add Key on the logged-in link, against the mock: a
/// key check answers known; the first add is refused as an overlap, the
/// forced one adds; the stage stays character select. One answer per send.
#[test]
fn add_key_checks_then_adds_on_the_logged_in_link() {
    use crate::session::access_key::{AccessKeyOutcome, AddKeyOutcome};
    /// The overlap's net error (the overlap box).
    const OVERLAP: u32 = 0x68;
    let mut rig = Rig::new();
    rig.auth.add_key_errors.push_back(OVERLAP);
    let (mut flow, _) = rig.build();
    sign_in(&mut flow, PASSWORD);
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    let _ = flow.take_updates();
    let key = "INVENTEDKEY000000000000AB";
    flow.check_key(key)
        .expect("character select admits a key check");
    let mut updates = Vec::new();
    for _ in 0..8 {
        flow.pump(Duration::ZERO);
        updates.extend(flow.take_updates());
    }
    assert!(
        updates
            .iter()
            .any(|u| matches!(u, FlowUpdate::AccessKey(AccessKeyOutcome::Known(_))))
    );
    let mut added = Vec::new();
    for force in [false, true] {
        flow.add_key(key, force).expect("add");
        for _ in 0..8 {
            flow.pump(Duration::ZERO);
            added.extend(flow.take_updates().into_iter().filter_map(|u| match u {
                FlowUpdate::KeyAdded(o) => Some(o),
                _ => None,
            }));
        }
    }
    assert_eq!(
        added,
        [
            AddKeyOutcome::Refused { error: OVERLAP },
            AddKeyOutcome::Added
        ]
    );
    assert_eq!(flow.stage(), FlowStage::CharSelect);
}
