//! The sends in the client's order and writes, over synthesised bytes. Every expected write is
//! built from `eden_account`'s encoders, so a test compares whole plaintext runs: one
//! `Directive::Send` is one write.

use std::sync::{Arc, Mutex};

use eden_account::msg::ctoa::{
    AccountLoginPortal, CharacterSelect, RequestGameInstance, Unnamed1, Unnamed2,
};
use eden_account::msg::{ComputerName, CtoA, GameToken, Guid, MachineId, UserId, UserName};
use eden_core::journal::{JournalDirection, JournalEntry, JournalSink};

use super::{
    BUILD_ID, LOGIN_TRANS, MOTD_CRC, Peer, character, config, connected, error_response, key_frame,
    keyed, sends, signed_in,
};
use crate::CharacterName;
use crate::session::{Directive, LinkConfig, Session, SessionEvent, SessionState};

/// The driver's OS millisecond time in these tests. Even, so `| 1` shows.
const OS_TIME: u32 = 0x0055_6600;

fn enc(msgs: &[CtoA<'_>]) -> Vec<u8> {
    let mut out = Vec::new();
    for msg in msgs {
        out.extend(msg.to_vec(true).expect("encodes"));
    }
    out
}

/// `AtoC 1 RegisterResponse {u32, ETerritory}`.
fn register(territory: u32) -> Vec<u8> {
    let mut out = 1u16.to_le_bytes().to_vec();
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&territory.to_le_bytes());
    out
}

/// A login `AtoC 17` with this territory and current character.
fn account_info(trans: u32, territory: u32, current: [u8; 16]) -> Vec<u8> {
    let mut out = 17u16.to_le_bytes().to_vec();
    out.extend_from_slice(&trans.to_le_bytes());
    out.extend_from_slice(&territory.to_le_bytes());
    out.extend_from_slice(&[0; 4 + 8 + 8]);
    out.extend_from_slice(&[0x11; 16]);
    out.extend_from_slice(&current);
    out.extend_from_slice(&8u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.push(0);
    out.extend_from_slice(&0u32.to_le_bytes());
    out
}

/// Two characters (both `AtoC 7` `Guid` `0x44…`, outposts 400 and 401),
/// then `AtoC 17`, then the completion.
fn login_reply(territory: u32, current: [u8; 16]) -> Vec<u8> {
    let mut out = character(LOGIN_TRANS, "Test Alpha", 400, 0);
    out.extend(character(LOGIN_TRANS, "Test Beta", 401, 0));
    out.extend(account_info(LOGIN_TRANS, territory, current));
    out.extend(error_response(LOGIN_TRANS, 0));
    out
}

fn one_send(out: &[Directive]) -> Vec<u8> {
    let runs = sends(out);
    assert_eq!(runs.len(), 1, "one flush, got {out:?}");
    runs[0].clone()
}

/// Keyed; the `{1, 2}` flush already opened by the peer.
fn awaiting_register() -> (Session, Peer, Vec<Directive>) {
    awaiting_register_with(config())
}

fn awaiting_register_with(config: LinkConfig) -> (Session, Peer, Vec<Directive>) {
    let mut session = Session::new(config);
    let mut peer = Peer::new();
    session
        .handle(SessionEvent::PortalSignedIn(signed_in()))
        .unwrap();
    session.handle(SessionEvent::Connected).unwrap();
    let out = session
        .handle(SessionEvent::Received(&key_frame()))
        .unwrap();
    for bytes in sends(&out) {
        let _ = peer.open(bytes.clone());
    }
    (session, peer, out)
}

fn logging_in() -> (Session, Peer) {
    let (mut session, mut peer, _) = awaiting_register();
    session.set_os_time(OS_TIME);
    let out = session
        .handle(SessionEvent::Received(&peer.seal(register(2))))
        .unwrap();
    for bytes in sends(&out) {
        let _ = peer.open(bytes.clone());
    }
    (session, peer)
}

fn pregame(territory: u32, current: [u8; 16]) -> (Session, Peer) {
    let (mut session, mut peer) = logging_in();
    let out = session
        .handle(SessionEvent::Received(
            &peer.seal(login_reply(territory, current)),
        ))
        .unwrap();
    for bytes in sends(&out) {
        let _ = peer.open(bytes.clone());
    }
    assert_eq!(session.state(), SessionState::Pregame);
    (session, peer)
}

/// `{1, 2}` leave in ONE write, then Nagling goes off; nothing else until
/// `AtoC 1` — no login, no heartbeat. A non-English text language rides the
/// same write, last, as `CtoA 22 {language}`; English sends no `22`.
#[test]
fn keying_flushes_one_and_two_together_and_waits_for_atoc_1() {
    for language in [0, 3] {
        let mut session = connected(Session::new(LinkConfig {
            language,
            ..config()
        }));
        let mut peer = Peer::new();
        let out = session
            .handle(SessionEvent::Received(&key_frame()))
            .unwrap();

        let user_name = UserName::new("Wyatt".to_owned());
        let computer_name = ComputerName::new("Wyatt-PC".to_owned());
        let machine_id = MachineId::new(Guid::new([0xCD; 16]));
        let mut want = vec![
            CtoA::Unnamed1(Unnamed1 {
                user_name: &user_name,
                computer_name: &computer_name,
            }),
            CtoA::Unnamed2(Unnamed2 {
                build_id: BUILD_ID,
                machine_id: &machine_id,
            }),
        ];
        if language != 0 {
            want.push(CtoA::SetLanguage { language: 3 });
        }
        assert_eq!(peer.open(one_send(&out)), enc(&want), "language {language}");
        assert!(
            matches!(out.last(), Some(Directive::DisableNagling)),
            "language {language}"
        );
        assert!(
            !out.iter().any(|d| matches!(d, Directive::ArmHeartbeat)),
            "language {language}"
        );
        assert_eq!(session.state(), SessionState::LinkEncrypted);
    }
}

/// The first `AtoC 1` draws `{ping, CtoA 35 crc, CtoA 56}` in one write
/// and arms the heartbeat there.
#[test]
fn the_first_atoc_1_sends_ping_motd_crc_and_login_in_one_flush() {
    let (mut session, mut peer, _) = awaiting_register();
    session.set_os_time(OS_TIME);
    let out = session
        .handle(SessionEvent::Received(&peer.seal(register(2))))
        .unwrap();

    let user_id = UserId::new(Guid::new([0x11; 16]));
    let game_token = GameToken::new(Guid::new([0x22; 16]));
    let want = enc(&[
        CtoA::Ping {
            timestamp: OS_TIME | 1,
        },
        CtoA::MotdCrc { crc32: MOTD_CRC },
        CtoA::AccountLoginPortal(AccountLoginPortal {
            trans: LOGIN_TRANS,
            user_id: &user_id,
            game_token: &game_token,
            character_name: "",
        }),
    ]);
    assert_eq!(peer.open(one_send(&out)), want);
    assert!(out.iter().any(|d| matches!(d, Directive::ArmHeartbeat)));
    assert_eq!(session.state(), SessionState::AccountLoginSent);

    // A second `AtoC 1` on the connection changes nothing.
    let out = session
        .handle(SessionEvent::Received(&peer.seal(register(2))))
        .unwrap();
    assert!(out.is_empty());
    assert_eq!(session.state(), SessionState::AccountLoginSent);
}

/// The journal has one line per message sent, though several leave in one
/// write: its own opcode, without the provenance bit, and its own length.
/// Catches a line per write, which hid `2`, `35`, `56` and `13`.
#[test]
fn the_journal_names_every_message_of_a_shared_write() {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let sink: JournalSink = {
        let lines = Arc::clone(&lines);
        Arc::new(move |e: JournalEntry| {
            if e.direction == JournalDirection::Out {
                lines.lock().unwrap().push((e.opcode, e.len));
            }
        })
    };
    let mut session = Session::new(config()).with_journal(Some(sink));
    let mut peer = Peer::new();
    let mut written = 0;
    let mut feed = |session: &mut Session, bytes: Vec<u8>| {
        let out = session.handle(SessionEvent::Received(&bytes)).unwrap();
        for bytes in sends(&out) {
            written += bytes.len();
        }
    };
    session
        .handle(SessionEvent::PortalSignedIn(signed_in()))
        .unwrap();
    // The handshake frames carry no opcode and are not journalled.
    session.handle(SessionEvent::Connected).unwrap();
    feed(&mut session, key_frame());
    feed(&mut session, peer.seal(register(2)));
    feed(&mut session, peer.seal(login_reply(2, [0x33; 16])));
    let out = session.sign_out().unwrap();
    written += one_send(&out).len();

    let lines = lines.lock().unwrap();
    let opcodes: Vec<u16> = lines.iter().map(|(opcode, _)| *opcode).collect();
    assert_eq!(opcodes, [1, 2, 0, 35, 56, 14, 14, 13]);
    assert_eq!(lines.iter().map(|(_, len)| len).sum::<usize>(), written);
}

/// `-character` is named in `CtoA 56`, as the login sends its command-line
/// parameter; a name the `wstr[20]` cannot carry goes as `""` rather than failing
/// the login.
#[test]
fn the_login_message_names_the_command_line_character() {
    let user_id = UserId::new(Guid::new([0x11; 16]));
    let game_token = GameToken::new(Guid::new([0x22; 16]));
    for (given, sent) in [
        ("Qz Login Pick", "Qz Login Pick"),
        ("Qz Nineteen Units X", "Qz Nineteen Units X"),
        ("Qz Twenty Units Name", ""),
    ] {
        let name = CharacterName::new(given.to_owned());
        let (mut session, mut peer, _) =
            awaiting_register_with(config().with_login_character(Some(&name)));
        session.set_os_time(OS_TIME);
        let out = session
            .handle(SessionEvent::Received(&peer.seal(register(2))))
            .unwrap();
        let want = enc(&[
            CtoA::Ping {
                timestamp: OS_TIME | 1,
            },
            CtoA::MotdCrc { crc32: MOTD_CRC },
            CtoA::AccountLoginPortal(AccountLoginPortal {
                trans: LOGIN_TRANS,
                user_id: &user_id,
                game_token: &game_token,
                character_name: sent,
            }),
        ]);
        assert_eq!(peer.open(one_send(&out)), want, "{given:?}");
        assert_eq!(session.state(), SessionState::AccountLoginSent);
    }
}

/// A successful login sends `CtoA 14 {1}` on its own.
#[test]
fn a_successful_login_sends_player_status_online() {
    let (mut session, mut peer) = logging_in();
    let out = session
        .handle(SessionEvent::Received(
            &peer.seal(login_reply(2, [0x33; 16])),
        ))
        .unwrap();
    assert_eq!(
        peer.open(one_send(&out)),
        enc(&[CtoA::SetPlayerStatus { status: 1 }])
    );
}

/// Every character-select build sends `CtoA 53` on the next transaction
/// when the home territory is at most 3 — and so the select that follows is
/// on the expected transaction.
#[test]
fn each_char_select_build_asks_for_the_promotion_bits() {
    let (mut session, mut peer) = pregame(2, [0x33; 16]);
    for trans in [2, 3] {
        let out = session.char_select_built().unwrap();
        assert_eq!(
            peer.open(one_send(&out)),
            enc(&[CtoA::ShopGetPromotionBits { trans }])
        );
    }
    let out = session.select_character(0).unwrap();
    assert_eq!(
        peer.open(one_send(&out)),
        enc(&[CtoA::CharacterSelect(CharacterSelect {
            trans: 4,
            name: "Test Alpha",
        })])
    );
}

/// The login `AtoC 17`'s content bits reach the roster as masks; this fixture's
/// are zero, so it is restricted.
#[test]
fn the_login_content_bits_reach_the_roster() {
    let (session, _peer) = pregame(2, [0x33; 16]);
    let roster = session.pregame().expect("a roster");
    assert_eq!(roster.chapter_masks(), Some(crate::ChapterMasks::default()));
    assert!(roster.account_restricted());
}

/// The pending `CtoA 53`'s `AtoC 38` value is kept for character select, once;
/// another transaction's is not.
#[test]
fn the_promotion_bits_answer_is_kept_once() {
    let atoc_38 = |trans: u32, bits: u32| {
        let mut out = 38u16.to_le_bytes().to_vec();
        out.extend_from_slice(&trans.to_le_bytes());
        out.extend_from_slice(&bits.to_le_bytes());
        out
    };
    let (mut session, mut peer) = pregame(2, [0x33; 16]);
    let out = session.char_select_built().unwrap();
    let _ = peer.open(one_send(&out));
    session
        .handle(SessionEvent::Received(&peer.seal(atoc_38(9, 1))))
        .unwrap();
    assert_eq!(session.take_promotion_bits(), None, "not the pending trans");
    session
        .handle(SessionEvent::Received(&peer.seal(atoc_38(2, 1))))
        .unwrap();
    assert_eq!(session.take_promotion_bits(), Some(1));
    assert_eq!(session.take_promotion_bits(), None, "taken once");
}

/// A home territory past 3 asks for nothing, -1 (`0xFFFF_FFFF`) included.
#[test]
fn a_territory_past_3_builds_char_select_silently() {
    for territory in [0xFFFF_FFFF, 5] {
        let (mut session, _) = pregame(territory, [0x33; 16]);
        assert!(
            session.char_select_built().unwrap().is_empty(),
            "territory {territory}"
        );
        assert_eq!(session.next_transaction(), 2, "no transaction consumed");
    }
}

/// Play of another character: `CtoA 10`; on its success
/// `{14 {1}, 41}` in one write.
#[test]
fn playing_another_character_selects_then_sends_status_and_request_together() {
    let (mut session, mut peer) = pregame(2, [0x33; 16]);
    let out = session.play(1).unwrap();
    let select = peer.open(one_send(&out));
    assert_eq!(u16::from_le_bytes([select[0], select[1]]), 0x800A);

    let out = session
        .handle(SessionEvent::Received(&peer.seal(error_response(2, 0))))
        .unwrap();
    assert_eq!(
        peer.open(one_send(&out)),
        enc(&[
            CtoA::SetPlayerStatus { status: 1 },
            CtoA::RequestGameInstance(RequestGameInstance {
                trans: 3,
                map_type: 0,
                map_id: 401,
                region: 0,
                territory: 0,
                language: 0,
            }),
        ])
    );
    assert_eq!(session.state(), SessionState::PlayInstanceRequested);
}

/// Play of the account's current character skips `CtoA 10`.
#[test]
fn playing_the_current_character_skips_the_select() {
    let (mut session, mut peer) = pregame(2, [0x44; 16]);
    let out = session.play(0).unwrap();
    assert_eq!(
        peer.open(one_send(&out)),
        enc(&[
            CtoA::SetPlayerStatus { status: 1 },
            CtoA::RequestGameInstance(RequestGameInstance {
                trans: 2,
                map_type: 0,
                map_id: 400,
                region: 0,
                territory: 0,
                language: 0,
            }),
        ])
    );
    assert_eq!(session.state(), SessionState::PlayInstanceRequested);
}

/// The character select's status override pick rides the
/// Play's `14`, for the current character and after a select; a value past the
/// four statuses sends online. Fails when `play.status` is replaced by online
/// in `request_instance`.
#[test]
fn the_play_sends_the_status_pick() {
    use crate::friends::status;
    let (mut session, mut peer) = pregame(2, [0x44; 16]);
    let out = session
        .play_with_status(0, u32::from(status::AWAY))
        .unwrap();
    let sent = peer.open(one_send(&out));
    assert_eq!(
        sent[..enc(&[CtoA::SetPlayerStatus { status: 3 }]).len()],
        enc(&[CtoA::SetPlayerStatus { status: 3 }])[..]
    );
    let (mut session, mut peer) = pregame(2, [0x33; 16]);
    let out = session.play_with_status(1, u32::from(status::DND)).unwrap();
    let _select = peer.open(one_send(&out));
    let out = session
        .handle(SessionEvent::Received(&peer.seal(error_response(2, 0))))
        .unwrap();
    let sent = peer.open(one_send(&out));
    let dnd = enc(&[CtoA::SetPlayerStatus { status: 2 }]);
    assert_eq!(sent[..dnd.len()], dnd[..]);
    assert_eq!(
        crate::session::play::login_status(4),
        1,
        "status 4 at login completion"
    );
    assert_eq!(crate::session::play::login_status(0), 0, "offline");
}

/// Leaving the world for character select: from the Play's instance, exactly `CtoA 14 {0}`
/// in one write, no goodbye, no close, back to Pregame; from anywhere else refused, with
/// nothing sent.
#[test]
fn leaving_the_game_flushes_offline_alone_and_keeps_the_link() {
    let (mut session, mut peer) = pregame(2, [0x44; 16]);
    assert!(matches!(
        session.leave_game(),
        Err(crate::session::SessionError::OutOfOrder { .. })
    ));
    let out = session.play(0).unwrap();
    let _ = peer.open(one_send(&out));
    assert!(
        session.leave_game().is_err(),
        "no instance handed out yet: refused"
    );
    let out = session
        .handle(SessionEvent::Received(
            &peer.seal(super::play::redirect(2, 400)),
        ))
        .unwrap();
    assert!(matches!(out.as_slice(), [Directive::ConnectGame(_)]));
    assert_eq!(session.state(), SessionState::PlayInstance);

    let out = session.leave_game().unwrap();
    assert_eq!(
        peer.open(one_send(&out)),
        enc(&[CtoA::SetPlayerStatus { status: 0 }])
    );
    assert_eq!(out.len(), 1, "no Disconnect");
    assert_eq!(session.state(), SessionState::Pregame);
    assert!(session.game_handoff().is_none(), "the Play is forgotten");
    assert!(session.leave_game().is_err(), "once");
}

/// The logout pair `{14 {0}, 13}` leaves in one write, then the close, from
/// the login in flight and from character select alike.
#[test]
fn signing_out_flushes_offline_and_disconnect_together() {
    for (mut session, mut peer) in [keyed(), pregame(2, [0x33; 16])] {
        let out = session.sign_out().unwrap();
        assert_eq!(
            peer.open(one_send(&out)),
            enc(&[
                CtoA::SetPlayerStatus { status: 0 },
                CtoA::Disconnect { unnamed_04: 0 },
            ])
        );
        assert!(matches!(out.last(), Some(Directive::Disconnect)));
        assert_eq!(session.state(), SessionState::LinkClosing);

        session
            .handle(SessionEvent::Disconnected)
            .expect("the close is accepted");
        assert_eq!(session.state(), SessionState::Stopped);
    }
}

/// The transaction id is one process-wide counter, with no
/// per-connection reset, and its wrap skips `0`. A session takes the counter
/// where the last one left it; `0` is never handed out.
#[test]
fn the_transaction_counter_continues_across_sessions_and_skips_zero() {
    assert_eq!(
        Session::new(config())
            .with_first_transaction(0)
            .next_transaction(),
        1,
        "0 is the reserved sentinel"
    );

    let mut session = Session::new(config()).with_first_transaction(u32::MAX);
    let mut peer = Peer::new();
    session
        .handle(SessionEvent::PortalSignedIn(signed_in()))
        .unwrap();
    session.handle(SessionEvent::Connected).unwrap();
    let out = session
        .handle(SessionEvent::Received(&key_frame()))
        .unwrap();
    for bytes in sends(&out) {
        let _ = peer.open(bytes.clone());
    }
    let out = session
        .handle(SessionEvent::Received(&peer.seal(register(2))))
        .unwrap();
    let flush = peer.open(one_send(&out));
    // `{0, 35}` are 12 bytes; `56`'s transaction follows its opcode.
    assert_eq!(flush[14..18], u32::MAX.to_le_bytes(), "56 on the last id");
    assert_eq!(session.next_transaction(), 1, "the wrap skips 0");
}

/// A login whose `AtoC 17` EULA version is not the home territory's (this
/// fixture's is 0) asks for the dialog; its Accept sends `CtoA 38 {u8 version}`
/// (the made-up rows' territory 2: 8) and asks no more.
#[test]
fn an_old_eula_is_due_and_its_accept_sends_the_version() {
    crate::eula::use_test_eulas();
    let (mut session, mut peer) = pregame(2, [0x33; 16]);
    let due = session.eula_due().expect("due");
    assert_eq!(due.version, 8);
    let out = session.accept_eula(due.version).unwrap();
    assert_eq!(
        peer.open(one_send(&out)),
        enc(&[CtoA::AccountSetEulaVersion { version: 8 }])
    );
    assert_eq!(session.eula_due(), None);
}

/// The login transaction's `AtoC 20`
/// status 2 or 3 asks for the validation dialog; 1 does not.
#[test]
fn a_rejected_email_status_on_the_login_is_kept() {
    for (status, due) in [(1u32, false), (2, true), (3, true), (4, false)] {
        let (mut session, mut peer) = logging_in();
        let mut reply = 20u16.to_le_bytes().to_vec();
        reply.extend_from_slice(&LOGIN_TRANS.to_le_bytes());
        reply.extend_from_slice(&status.to_le_bytes());
        reply.extend(login_reply(2, [0x33; 16]));
        session
            .handle(SessionEvent::Received(&peer.seal(reply)))
            .unwrap();
        assert_eq!(session.email_validation_due(), due, "status {status}");
    }
}

/// A forced rename sends `CtoA 42 {trans, old,
/// new}`; its `AtoC 3` success renames the card, so the next select names
/// the new name; a refusal changes nothing.
#[test]
fn a_rename_sends_42_and_renames_on_success() {
    use crate::session::RenameOutcome;
    use eden_account::msg::ctoa::CharacterRename;
    let (mut session, mut peer) = pregame(2, [0x33; 16]);
    let out = session.rename_character(0, "Test Gamma", false).unwrap();
    assert_eq!(
        peer.open(one_send(&out)),
        enc(&[CtoA::CharacterRename(CharacterRename {
            trans: 2,
            old_name: "Test Alpha",
            new_name: "Test Gamma",
        })])
    );
    session
        .handle(SessionEvent::Received(&peer.seal(error_response(2, 0))))
        .unwrap();
    assert_eq!(
        session.take_rename_outcome(),
        Some(RenameOutcome::Renamed { index: 0 })
    );
    let out = session.select_character(0).unwrap();
    assert_eq!(
        peer.open(one_send(&out)),
        enc(&[CtoA::CharacterSelect(CharacterSelect {
            trans: 3,
            name: "Test Gamma",
        })])
    );
}

/// A refused rename (any net error) leaves the name.
#[test]
fn a_refused_rename_changes_nothing() {
    use crate::session::RenameOutcome;
    let (mut session, mut peer) = pregame(2, [0x33; 16]);
    let out = session.rename_character(1, "Test Gamma", true).unwrap();
    let _ = peer.open(one_send(&out));
    session
        .handle(SessionEvent::Received(&peer.seal(error_response(2, 0x2e))))
        .unwrap();
    assert_eq!(
        session.take_rename_outcome(),
        Some(RenameOutcome::Refused { error: 0x2e })
    );
    let out = session.select_character(1).unwrap();
    assert_eq!(
        peer.open(one_send(&out)),
        enc(&[CtoA::CharacterSelect(CharacterSelect {
            trans: 3,
            name: "Test Beta",
        })])
    );
}

/// The resend sends `CtoA 23 {trans}` and
/// its `AtoC 3` comes back once; a second resend waits for the first.
#[test]
fn a_resend_sends_23_and_reports_its_answer() {
    let (mut session, mut peer) = pregame(2, [0x33; 16]);
    let out = session.resend_email().unwrap();
    assert_eq!(
        peer.open(one_send(&out)),
        enc(&[CtoA::AccountResendEmail { trans: 2 }])
    );
    assert!(session.resend_email().is_err(), "one at a time");
    session
        .handle(SessionEvent::Received(&peer.seal(error_response(2, 0x11))))
        .unwrap();
    assert_eq!(session.take_resend_reply(), Some(0x11));
    assert_eq!(session.take_resend_reply(), None);
}
