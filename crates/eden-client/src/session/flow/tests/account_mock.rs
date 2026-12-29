//! The flow against **`eden-account`'s** mock server (`eden_account::mock`,
//! feature `mock-server`), not this crate's own: a cross-check of the
//! session's wire against a peer written from the protocol rather than from Eden's
//! encoder — an independent RC4 keying, a descriptor-table `CtoA` parser, and
//! `strict_order` (one write per `feed`).
//!
//! No socket: one [`AuthTransport::send`] is one `feed`, so write boundaries
//! are exactly the session's `Directive::Send`s.

use std::time::Duration;

use eden_account::crypto::PrivateExponent;
use eden_account::mock::{MockAuthServer, MockCharacter, MockError, MockScript, synthetic_summary};
use eden_account::msg::ctoa::opcode as op;
use eden_account::msg::{ComputerName, Guid, MachineId, UserName};

use super::super::mock::{MOCK_BUILD_ID, MockGame, MockGameScript, MockPortal, MockPortalScript};
use super::super::transport::{AuthTransport, LinkIoError, Received};
use super::pump_until;
use super::{FakeClock, MAP, PASSWORD, login};
use crate::session::LinkConfig;
use crate::session::flow::{Flow, FlowStage};

/// The account server mock behind this crate's byte seam.
#[derive(Debug)]
struct AccountPeer {
    server: MockAuthServer,
    /// The first wire fault the peer saw, if any.
    fault: Option<MockError>,
}

impl AuthTransport for AccountPeer {
    fn connect(&mut self) -> Result<(), LinkIoError> {
        Ok(())
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), LinkIoError> {
        self.server.feed(bytes).map_err(|error| {
            self.fault.get_or_insert(error);
            LinkIoError::Send
        })
    }

    fn disable_nagling(&mut self) {}

    fn receive(&mut self, _wait: Duration) -> Result<Received, LinkIoError> {
        let bytes = self.server.take_outbound();
        Ok(if bytes.is_empty() {
            Received::Nothing
        } else {
            Received::Bytes(bytes)
        })
    }

    fn disconnect(&mut self) {}
}

type AccountFlow = Flow<MockPortal, AccountPeer, MockGame<u32>, FakeClock>;

/// A link configuration for the account mock's synthetic group. Invented values
/// only.
fn config() -> LinkConfig {
    LinkConfig {
        build_id: MOCK_BUILD_ID,
        key_blob: MockAuthServer::client_key_blob(),
        exponent: PrivateExponent::new([0x5B; 64]),
        user_name: UserName::new("Wyatt".to_owned()),
        computer_name: ComputerName::new("Wyatt-PC".to_owned()),
        machine_id: MachineId::new(Guid::new([0xCD; 16])),
        motd_crc: 0,
        language: 0,
        login_character: None,
    }
}

fn flow(language: u32) -> AccountFlow {
    let script = MockScript {
        characters: vec![
            MockCharacter {
                name: "Synthetic Alpha".to_owned(),
                guid: [0x44; 16],
                summary: synthetic_summary(449),
            },
            MockCharacter {
                name: "Synthetic Beta".to_owned(),
                guid: [0x45; 16],
                summary: synthetic_summary(4),
            },
        ],
        ..MockScript::default()
    };
    Flow::new(
        MockPortal::new(MockPortalScript {
            password: PASSWORD.to_owned(),
            otp: None,
            game_accounts: 1,
        }),
        AccountPeer {
            server: MockAuthServer::new(script),
            fault: None,
        },
        MockGame::new(MockGameScript {
            map: MAP,
            world: vec![7],
            close_after_world: false,
            refuse_connect: false,
            ignore_leave: false,
            redirect: None,
            error_redirect: None,
        }),
        FakeClock::new(),
        Box::new(|| Ok(config())),
    )
    .with_language(language)
}

/// The opcodes of each read the peer saw, in order.
fn reads(peer: &AccountPeer) -> Vec<Vec<u16>> {
    let mut out: Vec<Vec<u16>> = Vec::new();
    let mut last = None;
    for msg in peer.server.received() {
        if last == Some(msg.read) {
            if let Some(read) = out.last_mut() {
                read.push(msg.opcode);
            }
        } else {
            out.push(vec![msg.opcode]);
            last = Some(msg.read);
        }
    }
    out
}

/// Sign-in → the account mock (strict order) → the roster it serves → Play of
/// the second character → its `AtoC 9` → the game link's map.
#[test]
fn the_session_passes_the_strict_auth_mock_to_the_map() {
    let mut flow = flow(0);
    flow.sign_in(login(), eden_core::Password::new(PASSWORD.to_owned()))
        .expect("sign-in");
    let stage = pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    assert_eq!(stage, FlowStage::CharSelect, "{:?}", flow.auth.fault);
    let roster = flow.roster().expect("roster");
    assert_eq!(roster.characters().len(), 2);
    assert_eq!(roster.characters()[1].last_outpost, 4);

    flow.char_select_shown();
    flow.pump(Duration::ZERO);
    flow.play(1).expect("play");
    let stage = pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_)));
    assert_eq!(stage, FlowStage::InWorld(MAP), "{:?}", flow.auth.fault);
    assert_eq!(flow.game.joined_map_id, Some(4));
    assert_eq!(flow.auth.fault, None);

    let reads = reads(&flow.auth);
    // A wire pin: retail's write grouping.
    let want: [&[u16]; 6] = [&[1, 2], &[0, 35, 56], &[14], &[53], &[10], &[14, 41]];
    assert_eq!(reads, want);
    // The build id reached the plaintext header both ends read.
    assert_eq!(flow.auth.server.header().map(|h| h[1]), Some(MOCK_BUILD_ID));
    // `CtoA 41 {trans, 0, lastOutpost, 0, 0, 0}` as the peer's table reads it.
    let request = flow
        .auth
        .server
        .received()
        .iter()
        .find(|m| m.opcode == op::REQUEST_GAME_INSTANCE)
        .expect("41 went out");
    assert_eq!(request.int(2), Some(4));
}

/// Every `22` the server read, by its value.
fn languages(peer: &AccountPeer) -> Vec<u32> {
    let read = peer.server.received().iter();
    read.filter(|m| m.opcode == op::SET_LANGUAGE)
        .filter_map(|m| m.int(0))
        .collect()
}

/// English sends no `22`, and neither does a language the client never tells
/// (7, 17); a change on the standing link goes at once and alone, English
/// too; the same language again and one never told send nothing.
#[test]
fn a_changed_language_is_told_once_on_the_standing_link() {
    for silent in [0, 7, 17] {
        let mut flow = flow(silent);
        flow.sign_in(login(), eden_core::Password::new(PASSWORD.to_owned()))
            .expect("sign-in");
        pump_until(&mut flow, |s| s == FlowStage::CharSelect);
        assert_eq!(flow.stage(), FlowStage::CharSelect);
        assert_eq!(
            reads(&flow.auth).first().map(Vec::as_slice),
            Some(&[1, 2][..])
        );
        assert!(languages(&flow.auth).is_empty(), "{silent}");
    }

    let mut flow = flow(3);
    flow.sign_in(login(), eden_core::Password::new(PASSWORD.to_owned()))
        .expect("sign-in");
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    let before = reads(&flow.auth).len();
    for language in [3, 5, 5, 7, 17, 0, 7] {
        flow.set_language(language);
        flow.pump(Duration::ZERO);
    }
    assert_eq!(flow.stage(), FlowStage::CharSelect, "{:?}", flow.auth.fault);
    assert_eq!(languages(&flow.auth), [3, 5, 0]);
    let after = reads(&flow.auth);
    assert_eq!(after.get(before..), Some(&[vec![22], vec![22]][..]));
}

/// The game link gets every choice, from the start on and with no login up
/// too; one never told (7, past the eleven) as `None`, and it leaves the
/// flow where it is.
#[test]
fn the_game_link_gets_every_language_choice() {
    let mut flow = flow(3);
    flow.set_language(4);
    flow.sign_in(login(), eden_core::Password::new(PASSWORD.to_owned()))
        .expect("sign-in");
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    flow.char_select_shown();
    flow.pump(Duration::ZERO);
    flow.play(1).expect("play");
    pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_)));
    for language in [5, 7, 0, 11, 256] {
        flow.set_language(language);
    }
    assert_eq!(
        flow.stage(),
        FlowStage::InWorld(MAP),
        "{:?}",
        flow.auth.fault
    );
    assert_eq!(
        flow.game.languages,
        [Some(3), Some(4), Some(5), None, Some(0), None, None]
    );
}

/// A language chosen before the link is keyed goes in the login's first
/// write, once.
#[test]
fn a_language_chosen_before_the_link_is_keyed_rides_the_first_write() {
    let mut flow = flow(3);
    flow.sign_in(login(), eden_core::Password::new(PASSWORD.to_owned()))
        .expect("sign-in");
    assert_eq!(flow.stage(), FlowStage::Connecting);
    flow.set_language(8);
    let stage = pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    assert_eq!(stage, FlowStage::CharSelect, "{:?}", flow.auth.fault);
    assert_eq!(
        reads(&flow.auth).first().map(Vec::as_slice),
        Some(&[1, 2, 22][..])
    );
    assert_eq!(languages(&flow.auth), [8]);
}
