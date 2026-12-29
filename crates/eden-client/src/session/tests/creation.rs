//! The account half of character creation, over synthesised bytes.
//!
//! A child of the session suite so it shares its keyed peer and fixtures.
//! Names are invented and the server messages are built from the wire
//! layouts.

use super::{
    LOGIN_TRANS, Peer, SELECT_TRANS, error_response, keyed, login_reply, open_all, sends, summary,
};
use crate::session::creation::CREATION_MAP_TYPE;
use crate::session::play::NET_ERROR_ASK_AGAIN;
use crate::session::{Directive, Session, SessionError, SessionEvent, SessionState};

/// After the login (trans 1) the creation request takes trans 2 and the
/// created character's `CtoA 10` trans 3.
const CREATION_TRANS: u32 = SELECT_TRANS;
const CREATED_SELECT_TRANS: u32 = SELECT_TRANS + 1;

/// The request's territory; an invented value.
const TERRITORY: u32 = 2;

fn pregame() -> (Session, Peer) {
    let (mut session, mut peer) = keyed();
    let reply = peer.seal(login_reply(&["Test Alpha"], &[1]));
    let out = session.handle(SessionEvent::Received(&reply)).unwrap();
    open_all(&mut peer, &out);
    assert_eq!(session.state(), SessionState::Pregame);
    (session, peer)
}

/// `AtoC 9`: `{trans, map_token, map_id, NetAddress(24), player_token}`.
fn redirect(trans: u32) -> Vec<u8> {
    let mut out = 9u16.to_le_bytes().to_vec();
    out.extend_from_slice(&trans.to_le_bytes());
    out.extend_from_slice(&0x0102_0304u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&9112u16.to_be_bytes());
    out.extend_from_slice(&[198, 51, 100, 9]);
    out.extend_from_slice(&[0; 16]);
    out.extend_from_slice(&0x0A0B_0C0Du32.to_le_bytes());
    out
}

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(*bytes[at..].first_chunk().unwrap())
}

/// Pregame → `CtoA 41` → `AtoC 9` → `ConnectGame` → (game link) →
/// `CtoA 10` with 392's name → `AtoC 3` → Pregame with the new card.
#[test]
fn a_creation_runs_from_the_instance_request_to_the_new_characters_selection() {
    let (mut session, mut peer) = pregame();

    let out = session.request_creation_instance(TERRITORY).unwrap();
    assert_eq!(session.state(), SessionState::CreationInstanceRequested);
    let request = peer.open(sends(&out)[0].clone());
    assert_eq!(request.len(), 26, "the CtoA 41 size");
    assert_eq!(u16::from_le_bytes([request[0], request[1]]), 0x8029);
    assert_eq!(u32_at(&request, 2), CREATION_TRANS);
    assert_eq!(u32_at(&request, 6), CREATION_MAP_TYPE);
    assert_eq!(u32_at(&request, 10), 0, "map id");
    assert_eq!(u32_at(&request, 14), 0);
    assert_eq!(u32_at(&request, 18), TERRITORY, "territory");
    assert_eq!(u32_at(&request, 22), 0, "language");

    let out = session
        .handle(SessionEvent::Received(&peer.seal(redirect(CREATION_TRANS))))
        .unwrap();
    assert_eq!(session.state(), SessionState::CreationInstance);
    let [Directive::ConnectGame(server)] = out.as_slice() else {
        panic!("expected one ConnectGame, got {out:?}");
    };
    assert_eq!(server.address.port, 9112);
    assert_eq!(format!("{:?}", out[0]), "ConnectGame(map 0)");

    // The game link reports 392; the driver hands its name and summary over.
    let created = "Test Gamma";
    let out = session
        .select_created_character(&units(created), &summary(248, 1, 0, false))
        .unwrap();
    assert_eq!(session.state(), SessionState::CharacterSelectSent);
    let select = peer.open(sends(&out)[0].clone());
    assert_eq!(u16::from_le_bytes([select[0], select[1]]), 0x800A);
    assert_eq!(u32_at(&select, 2), CREATED_SELECT_TRANS);
    let name_len = usize::from(u16::from_le_bytes([select[6], select[7]]));
    let sent: Vec<u16> = select[8..]
        .as_chunks::<2>()
        .0
        .iter()
        .take(name_len)
        .map(|p| u16::from_le_bytes([p[0], p[1]]))
        .collect();
    assert_eq!(sent, units(created), "392's name, verbatim");

    session
        .handle(SessionEvent::Received(
            &peer.seal(error_response(CREATED_SELECT_TRANS, 0)),
        ))
        .unwrap();
    assert_eq!(session.state(), SessionState::Pregame);
    let view = session.pregame().unwrap();
    assert_eq!(view.characters().len(), 2, "the new card joined the roster");
    assert_eq!(view.characters()[1].last_outpost, 248);
    assert_eq!(format!("{session:?}").matches("Gamma").count(), 0);

    // Its Play: `CtoA 41` takes the current territory and language `-1`.
    let out = session.play_created(1).unwrap();
    let flush = peer.open(sends(&out)[0].clone());
    let request = &flush[6..];
    assert_eq!(u32_at(request, 10), 248);
    assert_eq!(u32_at(request, 18), TERRITORY, "the current territory");
    assert_eq!(u32_at(request, 22), u32::MAX, "language id -1");
}

#[test]
fn a_creation_request_outside_pregame_is_refused() {
    let (mut session, _) = keyed();
    assert!(matches!(
        session.request_creation_instance(TERRITORY),
        Err(SessionError::OutOfOrder { .. })
    ));
    assert_eq!(session.state(), SessionState::AccountLoginSent);
}

/// `AtoC 3` with a net error on the creation's `CtoA 41`: back to pregame with
/// the error raised, nothing sent again even for the error a Play asks again
/// on (this request is mission 0), and a new creation may be asked for.
/// Another transaction's refusal changes nothing.
#[test]
fn a_refused_creation_request_goes_back_to_pregame_with_the_error() {
    for error in [5, NET_ERROR_ASK_AGAIN] {
        let (mut session, mut peer) = pregame();
        let out = session.request_creation_instance(TERRITORY).unwrap();
        let _ = peer.open(sends(&out)[0].clone());
        let other = peer.seal(error_response(LOGIN_TRANS, error));
        assert!(session.handle(SessionEvent::Received(&other)).is_ok());
        assert_eq!(session.state(), SessionState::CreationInstanceRequested);

        let refusal = peer.seal(error_response(CREATION_TRANS, error));
        assert!(matches!(
            session.handle(SessionEvent::Received(&refusal)),
            Err(SessionError::InstanceRefused { error: e, ask }) if e == error && ask.district == 0
        ));
        assert_eq!(session.state(), SessionState::Pregame);
        assert!(session.request_creation_instance(TERRITORY).is_ok());
    }
}

/// `AtoC 9` on another transaction, or with no request out, is counted and
/// connects nothing.
#[test]
fn a_redirect_that_answers_nothing_connects_nothing() {
    let (mut session, mut peer) = pregame();
    let before = session.dropped_messages();
    let out = session
        .handle(SessionEvent::Received(&peer.seal(redirect(CREATION_TRANS))))
        .unwrap();
    assert!(out.is_empty());
    assert_eq!(session.state(), SessionState::Pregame);

    let out = session.request_creation_instance(TERRITORY).unwrap();
    let _ = peer.open(sends(&out)[0].clone());
    let out = session
        .handle(SessionEvent::Received(&peer.seal(redirect(LOGIN_TRANS))))
        .unwrap();
    assert!(out.is_empty());
    assert_eq!(session.state(), SessionState::CreationInstanceRequested);
    assert_eq!(session.dropped_messages(), before + 2);
}

/// The created-character selection is only valid once the game link is owed,
/// and a bad name or summary changes nothing.
#[test]
fn a_created_selection_is_refused_before_the_instance_and_on_bad_input() {
    let (mut session, mut peer) = pregame();
    assert!(matches!(
        session.select_created_character(&units("Test Gamma"), &summary(1, 1, 0, false)),
        Err(SessionError::OutOfOrder { .. })
    ));

    let out = session.request_creation_instance(TERRITORY).unwrap();
    let _ = peer.open(sends(&out)[0].clone());
    session
        .handle(SessionEvent::Received(&peer.seal(redirect(CREATION_TRANS))))
        .unwrap();

    // An unpaired surrogate is not a name `CtoA 10` can carry.
    assert!(matches!(
        session.select_created_character(&[0xD800], &summary(1, 1, 0, false)),
        Err(SessionError::CreatedName)
    ));
    assert!(matches!(
        session.select_created_character(&units("Test Gamma"), &[1, 2, 3]),
        Err(SessionError::Summary(_))
    ));
    assert_eq!(session.state(), SessionState::CreationInstance);
    assert_eq!(session.pregame().unwrap().characters().len(), 1);
}
