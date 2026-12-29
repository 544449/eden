//! The key check's link, over synthesised bytes
//! (no host). The key is invented.

use eden_account::msg::CtoA;
use eden_account::msg::ctoa::{AccessKey, AccessKeyGetType};

use super::{MOTD_CRC, Peer, config, error_response, key_frame, sends};
use crate::session::access_key::AccessKeyOutcome;
use crate::session::{Directive, Session, SessionEvent, SessionState};

/// An invented, well-formed-looking key.
const KEY: &str = "AAAAA-BBBBB-CCCCC-DDDDD";

/// `AtoC 1 RegisterResponse {u32, territory}`.
fn register() -> Vec<u8> {
    let mut out = 1u16.to_le_bytes().to_vec();
    out.extend_from_slice(&[0; 8]);
    out
}

/// `AtoC 21 AccessKeyType` on `trans`, territory 0.
fn access_key_type(trans: u32) -> Vec<u8> {
    let mut out = 21u16.to_le_bytes().to_vec();
    out.extend_from_slice(&trans.to_le_bytes());
    out.extend_from_slice(&7u64.to_le_bytes());
    out.extend_from_slice(&0u64.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out
}

/// Keyed and registered: `CtoA 28` is out. Returns the plaintext of the
/// register's flush.
fn checking() -> (Session, Peer, Vec<u8>) {
    let mut session = Session::new(config());
    let mut peer = Peer::new();
    let out = session.begin_access_key_check(KEY).expect("fresh");
    assert!(matches!(out.as_slice(), [Directive::Connect]), "{out:?}");
    session.handle(SessionEvent::Connected).unwrap();
    let out = session
        .handle(SessionEvent::Received(&key_frame()))
        .unwrap();
    for bytes in sends(&out) {
        let _ = peer.open(bytes.clone());
    }
    let out = session
        .handle(SessionEvent::Received(&peer.seal(register())))
        .unwrap();
    let runs = sends(&out);
    assert_eq!(runs.len(), 1, "one flush");
    let plain = peer.open(runs[0].clone());
    (session, peer, plain)
}

/// The first `AtoC 1` sends the heartbeat, the MOTD CRC and `CtoA 28` (no
/// `CtoA 56`); `AtoC 21` on its transaction reports the key known, and an
/// `AtoC 3` refusal reports the error. Catches a login sent on the key link, a
/// missing `CtoA 28`, or an answer on another transaction taken.
#[test]
fn a_key_check_sends_ctoa_28_and_reads_its_answer() {
    let (mut session, mut peer, plain) = checking();
    assert_eq!(session.state(), SessionState::AccessKeyCheckSent);
    let mut want = CtoA::Ping { timestamp: 1 }.to_vec(true).unwrap();
    want.extend(CtoA::MotdCrc { crc32: MOTD_CRC }.to_vec(true).unwrap());
    want.extend(
        CtoA::AccessKeyGetType(AccessKeyGetType {
            trans: 1,
            key: AccessKey(KEY),
        })
        .to_vec(true)
        .unwrap(),
    );
    assert_eq!(plain, want);
    // Another transaction's answer is not this one's.
    session
        .handle(SessionEvent::Received(&peer.seal(access_key_type(9))))
        .unwrap();
    assert_eq!(session.take_access_key_outcome(), None);
    session
        .handle(SessionEvent::Received(&peer.seal(access_key_type(1))))
        .unwrap();
    assert!(matches!(
        session.take_access_key_outcome(),
        Some(AccessKeyOutcome::Known(t)) if t.trans == 1 && t.unnamed_08 == 7
    ));
    assert_eq!(session.state(), SessionState::AccessKeyChecked);

    let (mut session, mut peer, _) = checking();
    session
        .handle(SessionEvent::Received(&peer.seal(error_response(1, 102))))
        .unwrap();
    assert_eq!(
        session.take_access_key_outcome(),
        Some(AccessKeyOutcome::Refused { error: 102 })
    );
}
