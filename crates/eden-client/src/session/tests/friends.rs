//! The friend transactions over synthesised bytes.
//! Names and `Guid`s are invented.

use super::{Peer, error_response, in_pregame, sends, wstr};
use crate::friends::{FriendEvent, FriendSend};
use crate::session::{Session, SessionEvent};

const NET_ERROR: u32 = 0x24;

fn u(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// `AtoC 4 StringResponse {trans, wstr}`.
fn string_response(trans: u32, text: &str) -> Vec<u8> {
    let mut out = 4u16.to_le_bytes().to_vec();
    out.extend_from_slice(&trans.to_le_bytes());
    out.extend_from_slice(&wstr(text));
    out
}

/// Sends `send` and returns the plaintext the peer reads: one message.
fn sent(session: &mut Session, peer: &mut Peer, send: &FriendSend) -> Vec<u8> {
    let out = session.send_friend(send).expect("the link is up");
    let bytes = sends(&out);
    assert_eq!(bytes.len(), 1, "one message in one write");
    peer.open(bytes[0].clone())
}

fn opcode(plain: &[u8]) -> u16 {
    u16::from_le_bytes([plain[0], plain[1]]) & 0x7fff
}

fn trans(plain: &[u8]) -> u32 {
    u32::from_le_bytes([plain[2], plain[3], plain[4], plain[5]])
}

/// An add: `CtoA 26` on a fresh transaction; `AtoC 4` replaces the friend
/// name, `AtoC 3` reports the result with it.
#[test]
fn an_add_is_answered_with_the_servers_alias() {
    let (mut session, mut peer) = in_pregame();
    let plain = sent(
        &mut session,
        &mut peer,
        &FriendSend::Add {
            character_name: u("Qz Char"),
            friend_name: u("Qz Char"),
            state: 1,
        },
    );
    assert_eq!(opcode(&plain), 26);
    let t = trans(&plain);
    assert_eq!(
        session.take_friend_events(),
        Vec::<FriendEvent>::new(),
        "nothing until the reply"
    );
    let mut reply = string_response(t, "Qz Acct");
    reply.extend(error_response(t, 0));
    session
        .handle(SessionEvent::Received(&peer.seal(reply)))
        .expect("the reply decodes");
    assert_eq!(
        session.take_friend_events(),
        vec![FriendEvent::Answer {
            error: 0,
            state: 1,
            guid: [0; 16],
            character_name: u("Qz Char"),
            friend_name: u("Qz Acct"),
        }]
    );
    assert_eq!(session.dropped_messages(), 0, "both replies were the add's");
}

/// A remove refused: `CtoA 12` state 0; the `AtoC 3` error rides the
/// answer, and an empty `AtoC 4` keeps the name.
#[test]
fn a_refused_remove_carries_its_error() {
    let (mut session, mut peer) = in_pregame();
    let plain = sent(
        &mut session,
        &mut peer,
        &FriendSend::Update {
            guid: [0x5c; 16],
            friend_name: u("Qz Acct"),
            state: 0,
        },
    );
    assert_eq!(opcode(&plain), 12);
    assert_eq!(&plain[6..10], &0u32.to_le_bytes());
    assert_eq!(&plain[10..26], &[0x5c; 16]);
    let t = trans(&plain);
    let mut reply = string_response(t, "");
    reply.extend(error_response(t, NET_ERROR));
    session
        .handle(SessionEvent::Received(&peer.seal(reply)))
        .unwrap();
    assert_eq!(
        session.take_friend_events(),
        vec![FriendEvent::Answer {
            error: NET_ERROR,
            state: 0,
            guid: [0x5c; 16],
            character_name: Vec::new(),
            friend_name: u("Qz Acct"),
        }]
    );
}

/// A rename: `CtoA 27`; its `AtoC 3` reports the result; a reply on another
/// transaction is not the rename's.
#[test]
fn a_rename_posts_its_own_result() {
    let (mut session, mut peer) = in_pregame();
    let plain = sent(
        &mut session,
        &mut peer,
        &FriendSend::SetName {
            guid: [0x11; 16],
            name: u("Qz New"),
        },
    );
    assert_eq!(opcode(&plain), 27);
    let t = trans(&plain);
    let dropped = session.dropped_messages();
    session
        .handle(SessionEvent::Received(
            &peer.seal(error_response(t.wrapping_add(40), 0)),
        ))
        .unwrap();
    assert_eq!(session.take_friend_events(), Vec::<FriendEvent>::new());
    assert_eq!(session.dropped_messages(), dropped + 1);
    session
        .handle(SessionEvent::Received(&peer.seal(error_response(t, 0))))
        .unwrap();
    assert_eq!(
        session.take_friend_events(),
        vec![FriendEvent::Renamed {
            error: 0,
            guid: [0x11; 16],
            name: u("Qz New"),
        }]
    );
}

/// Before the link is encrypted there is nothing to send on.
#[test]
fn a_friend_request_before_the_link_is_out_of_order() {
    let mut session = Session::new(super::config());
    assert!(
        session
            .send_friend(&FriendSend::SetName {
                guid: [0; 16],
                name: u("Qz"),
            })
            .is_err()
    );
}

/// `AtoC 12 PlayerWhisper {u32, wstr[20], wstr[256]}` reaches the whisper
/// queue, not the drop count.
#[test]
fn a_whisper_from_elsewhere_is_queued_for_the_chat() {
    let (mut session, mut peer) = in_pregame();
    let mut msg = 12u16.to_le_bytes().to_vec();
    msg.extend_from_slice(&0u32.to_le_bytes());
    msg.extend_from_slice(&wstr("Qz Sender"));
    msg.extend_from_slice(&wstr("Qz text"));
    let dropped = session.dropped_messages();
    session
        .handle(SessionEvent::Received(&peer.seal(msg)))
        .unwrap();
    assert_eq!(session.dropped_messages(), dropped);
    assert_eq!(
        session.take_whispers(),
        vec![crate::friends::whisper::IncomingWhisper {
            sender: u("Qz Sender"),
            text: u("Qz text"),
        }]
    );
}

/// Catches another player's text ending the session: a whisper cut in the
/// middle of an emoji (a lone surrogate) arrives with its units as sent, as do
/// a friend's name, a system text and a string answer, and the session still
/// takes the next whisper.
///
/// It fails if any of the four is decoded strictly.
#[test]
fn a_text_with_a_cut_surrogate_pair_does_not_end_the_session() {
    let cut = [u16::from(b'Q'), 0xd83d];
    let cut_wstr = [2, cut[0], cut[1]].map(u16::to_le_bytes).concat();
    let message = |opcode: u16, parts: &[&[u8]]| {
        let mut msg = opcode.to_le_bytes().to_vec();
        msg.extend(parts.concat());
        msg
    };
    let word = 1u32.to_le_bytes();
    let (mut session, mut peer) = in_pregame();
    let whisper = message(12, &[&word, &cut_wstr, &cut_wstr]);
    for msg in [
        whisper.clone(),
        message(13, &[&word, &word, &cut_wstr, &cut_wstr]),
        message(10, &[&word, &word, &[7; 16], &cut_wstr]),
        message(11, &[&word, &[7; 16], &cut_wstr, &cut_wstr]),
        message(4, &[&word, &cut_wstr]),
        message(
            16,
            &[&word, &word, &[7; 16], &cut_wstr, &cut_wstr, &cut_wstr],
        ),
        whisper,
    ] {
        session
            .handle(SessionEvent::Received(&peer.seal(msg)))
            .expect("the session lives");
    }
    let arrived = crate::friends::whisper::IncomingWhisper {
        sender: cut.to_vec(),
        text: cut.to_vec(),
    };
    assert_eq!(session.take_whispers(), vec![arrived.clone(), arrived]);
    let texts = session.take_system_texts();
    assert_eq!(texts.first().map(|t| t.str2.as_slice()), Some(&cut[..]));
}

/// `AtoC 13 SendText {u32 net error, u32, wstr[256],
/// wstr[256]}` reaches the system-text queue, not the drop count.
#[test]
fn a_system_text_is_queued_for_the_chat() {
    let (mut session, mut peer) = in_pregame();
    let mut msg = 13u16.to_le_bytes().to_vec();
    msg.extend_from_slice(&2u32.to_le_bytes());
    msg.extend_from_slice(&5u32.to_le_bytes());
    msg.extend_from_slice(&wstr("Qz To"));
    msg.extend_from_slice(&wstr("Qz text"));
    let dropped = session.dropped_messages();
    session
        .handle(SessionEvent::Received(&peer.seal(msg)))
        .unwrap();
    assert_eq!(session.dropped_messages(), dropped);
    assert_eq!(
        session.take_system_texts(),
        vec![crate::chat::system_text::SystemText {
            reason: 2,
            value: 5,
            str1: u("Qz To"),
            str2: u("Qz text"),
        }]
    );
}
