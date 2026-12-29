//! What this suite proves, and what it deliberately does not.
//!
//! **Proved offline, and this is the whole of the session's load-bearing
//! property**: the session machine runs `Connected → Pregame → select →
//! Pregame → sign-out` over byte buffers, with a fixed exponent, synthesised
//! server bytes and no socket. Nothing here resolves a name, opens a
//! connection, or is skipped when a network is absent; a test that would
//! connect "if a network were present" is a live connection waiting for a CI
//! runner.
//!
//! **Not provable here, and named rather than papered over** — see
//! [`what_only_a_live_server_can_prove`] at the end of this file.
//!
//! # Two disciplines every fixture here obeys
//!
//! - **Synthetic bytes only.** Every server message below is built field by
//!   field from the wire tables.
//! - **No real character names.** The names below are invented.

use super::flow::mock::wstr;
use super::{
    DeleteOutcome, Directive, LinkConfig, MAX_MESSAGE_BYTES, Session, SessionError, SessionEvent,
    SessionState,
};
use eden_account::crypto::{
    CLIENT_KEY_BLOB_LEN, DH_VALUE_LEN, DhParams, KeyExchange, PrivateExponent, SERVER_MASK_LEN,
    SessionCiphers,
};
use eden_account::msg::handshake::HandshakeError;
use eden_account::msg::{ComputerName, Guid, MachineId, UserName};
use eden_portal::{Blocked, GameToken, SignedIn, UserId};

mod access_key;
/// Character creation's account half, sharing this suite's fixtures.
mod creation;
/// The friend transactions, sharing this suite's
/// fixtures.
mod friends;
/// A played character's summary, `CtoA 9`.
mod own_summary;
/// Play (edge 18), sharing this suite's fixtures.
mod play;
/// Retail's own sends and flushes.
mod retail_order;

// --- Fixtures ---------------------------------------------------------------

const BUILD_ID: u32 = 38_881;
/// `CtoA 35`'s CRC, invented.
const MOTD_CRC: u32 = 0x1234_ABCD;
const LOGIN_TRANS: u32 = 1;
const SELECT_TRANS: u32 = 2;

/// A well-formed key blob for a group nobody uses.
///
/// `{u32 version = 1, u32 g, u8 N[64], u8 B[64]}`. `N` is odd and `B` is
/// non-zero and below it, which is the whole of what `DhParams` requires. The
/// real group is build-coupled and must not be hard-coded into Eden,
/// and a *test* group makes that impossible to do by
/// accident here.
fn key_blob() -> [u8; CLIENT_KEY_BLOB_LEN] {
    let mut blob = [0u8; CLIENT_KEY_BLOB_LEN];
    blob[0..4].copy_from_slice(&1u32.to_le_bytes());
    blob[4..8].copy_from_slice(&2u32.to_le_bytes());
    // N = 2^512 - 1: odd, and larger than any 64-byte B.
    blob[8..72].fill(0xFF);
    // B, arbitrary and below N.
    for (i, byte) in blob[72..136].iter_mut().enumerate() {
        *byte = u8::try_from(i % 251).unwrap_or(1) | 1;
    }
    blob
}

/// The fixed exponent every test drives the exchange with.
///
/// A fixed `r` rather than `PrivateExponent::random`, which is what makes
/// this suite deterministic.
fn exponent() -> PrivateExponent {
    let mut bytes = [0u8; DH_VALUE_LEN];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::try_from(i).unwrap_or(0).wrapping_mul(7).wrapping_add(3);
    }
    PrivateExponent::new(bytes)
}

/// The 20-byte masked key `E` the server sends in its `0x16` frame.
const SERVER_MASK: [u8; SERVER_MASK_LEN] = [
    0x5a, 0x01, 0x7f, 0x22, 0x93, 0x0c, 0xde, 0x44, 0x11, 0x68, 0xa3, 0x30, 0x02, 0xf1, 0x9c, 0x57,
    0x88, 0x21, 0x6b, 0xbe,
];

fn config() -> LinkConfig {
    LinkConfig {
        build_id: BUILD_ID,
        key_blob: key_blob(),
        exponent: exponent(),
        // The placeholders Headquarter sends for the
        // OS-scope fields. The machine never reads the OS for these.
        user_name: UserName::new("Wyatt".to_owned()),
        computer_name: ComputerName::new("Wyatt-PC".to_owned()),
        machine_id: MachineId::new(Guid::new([0xCD; 16])),
        motd_crc: MOTD_CRC,
        language: 0,
        login_character: None,
    }
}

fn signed_in() -> SignedIn {
    SignedIn {
        user_id: UserId::new([0x11; 16]),
        game_token: GameToken::new([0x22; 16]),
        refresh_token: None,
        expires_in: None,
    }
}

/// The other end of the RC4 pair.
///
/// Keyed from the *same* exchange and the same mask, which is legitimate
/// rather than a shortcut: `SessionCiphers::new` clones one keyed context into
/// both directions, so this peer's send keystream **is** the session's receive
/// keystream and vice versa. Every byte must still pass through in order —
/// RC4 is not reorderable.
struct Peer {
    ciphers: SessionCiphers,
}

impl Peer {
    fn new() -> Self {
        let params = DhParams::from_client_key_blob(&key_blob()).expect("the test blob is valid");
        let exchange = KeyExchange::start(&params, &exponent());
        Self {
            ciphers: exchange.accept_server_mask(&SERVER_MASK),
        }
    }

    /// Server → client.
    fn seal(&mut self, mut plain: Vec<u8>) -> Vec<u8> {
        self.ciphers.encrypt_outbound(&mut plain);
        plain
    }

    /// Client → server. Every client send must pass through this, in order.
    fn open(&mut self, mut cipher: Vec<u8>) -> Vec<u8> {
        self.ciphers.decrypt_inbound(&mut cipher);
        cipher
    }
}

/// The server's `0x16` raw frame carrying `E`.
fn key_frame() -> Vec<u8> {
    let mut frame = vec![0x00, 0x16];
    frame.extend_from_slice(&SERVER_MASK);
    frame
}

fn arr(bytes: &[u8]) -> Vec<u8> {
    let mut out = u16::try_from(bytes.len())
        .unwrap_or(0)
        .to_le_bytes()
        .to_vec();
    out.extend_from_slice(bytes);
    out
}

/// A version-8 character summary, 62 bytes, built from the summary's field
/// table. Invented values throughout.
fn summary(last_outpost: u16, level: u8, campaign: u8, in_guild: bool) -> Vec<u8> {
    let mut bytes = vec![0u8; 62];
    bytes[0..2].copy_from_slice(&8u16.to_le_bytes());
    bytes[2..4].copy_from_slice(&last_outpost.to_le_bytes());
    // Appearance at +0x08; bits 20..23 are the primary profession.
    bytes[8..12].copy_from_slice(&(0x0040_0000u32).to_le_bytes());
    if in_guild {
        bytes[12..28].fill(0x77);
    }
    // Flags at +0x1c: campaign in 0..3, level in 4..8, PvP at 9, secondary
    // profession in 10..13.
    let flags = u16::from(campaign & 0xF)
        | (u16::from(level & 0x1F) << 4)
        | (u16::from(campaign == 0) << 9)
        | (3u16 << 10);
    bytes[28..30].copy_from_slice(&flags.to_le_bytes());
    bytes[32] = 5;
    bytes
}

fn character(trans: u32, name: &str, last_outpost: u16, error: u32) -> Vec<u8> {
    let mut out = 7u16.to_le_bytes().to_vec();
    out.extend_from_slice(&trans.to_le_bytes());
    out.extend_from_slice(&[0x44; 16]);
    out.extend_from_slice(&error.to_le_bytes());
    out.extend_from_slice(&wstr(name));
    out.extend_from_slice(&arr(&summary(last_outpost, 20, 1, false)));
    out
}

fn account_info(trans: u32, features: &[u32]) -> Vec<u8> {
    let mut out = 17u16.to_le_bytes().to_vec();
    out.extend_from_slice(&trans.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes()); // territory
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u64.to_le_bytes());
    out.extend_from_slice(&0u64.to_le_bytes());
    out.extend_from_slice(&[0x11; 16]); // account Guid
    out.extend_from_slice(&[0x33; 16]); // character Guid
    out.extend_from_slice(&8u32.to_le_bytes()); // the billing info
    let mut bytes = Vec::new();
    for feature in features {
        bytes.extend_from_slice(&feature.to_le_bytes());
    }
    out.extend_from_slice(&arr(&bytes));
    out.push(0);
    out.extend_from_slice(&0u32.to_le_bytes());
    out
}

fn error_response(trans: u32, error: u32) -> Vec<u8> {
    let mut out = 3u16.to_le_bytes().to_vec();
    out.extend_from_slice(&trans.to_le_bytes());
    out.extend_from_slice(&error.to_le_bytes());
    out
}

fn email_status(trans: u32) -> Vec<u8> {
    let mut out = 20u16.to_le_bytes().to_vec();
    out.extend_from_slice(&trans.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out
}

/// `AtoC 0 PingResponse` — the reply to the heartbeat, which the client
/// ignores. Stands in here for the seven opcodes the login route carries that
/// the pregame path does not want.
fn ping_response() -> Vec<u8> {
    let mut out = 0u16.to_le_bytes().to_vec();
    out.extend_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
    out
}

/// The whole login reply, in the client's order: the character
/// records **first**, then `AccountInfo`, then the transaction's completion.
fn login_reply(names: &[&str], features: &[u32]) -> Vec<u8> {
    let mut out = Vec::new();
    for (i, name) in names.iter().enumerate() {
        out.extend_from_slice(&character(
            LOGIN_TRANS,
            name,
            u16::try_from(i).unwrap_or(0).wrapping_add(400),
            0,
        ));
    }
    out.extend_from_slice(&account_info(LOGIN_TRANS, features));
    out.extend_from_slice(&error_response(LOGIN_TRANS, 0));
    out
}

fn sends(directives: &[Directive]) -> Vec<&Vec<u8>> {
    directives
        .iter()
        .filter_map(|d| match d {
            Directive::Send(bytes) => Some(bytes),
            _ => None,
        })
        .collect()
}

/// `session` signed in at the portal and connected: the server's key frame is
/// next.
fn connected(mut session: Session) -> Session {
    session
        .handle(SessionEvent::PortalSignedIn(signed_in()))
        .expect("accepted");
    session.handle(SessionEvent::Connected).expect("accepted");
    session
}

/// Drives a session to [`SessionState::AccountLoginSent`] and returns it with
/// a peer whose keystreams are aligned with it.
fn keyed() -> (Session, Peer) {
    let mut session = Session::new(config());
    let mut peer = Peer::new();

    session
        .handle(SessionEvent::PortalSignedIn(signed_in()))
        .expect("the portal result is accepted");
    let handshake = session
        .handle(SessionEvent::Connected)
        .expect("the connect header and the client public are produced");
    assert_eq!(sends(&handshake).len(), 2, "edge 8 and edge 9");

    let out = session
        .handle(SessionEvent::Received(&key_frame()))
        .expect("the server key frame keys the link");
    // Keep the peer's decrypt keystream aligned with the client's sends:
    // `{1, 2}`, then — on `AtoC 1` — `{0, 35, 56}`.
    for bytes in sends(&out) {
        let _ = peer.open(bytes.clone());
    }
    let out = session
        .handle(SessionEvent::Received(&peer.seal(register_response())))
        .expect("AtoC 1 releases the login");
    for bytes in sends(&out) {
        let _ = peer.open(bytes.clone());
    }
    assert_eq!(session.state(), SessionState::AccountLoginSent);
    (session, peer)
}

/// `AtoC 1 RegisterResponse {u32, ETerritory 2}`.
fn register_response() -> Vec<u8> {
    let mut out = 1u16.to_le_bytes().to_vec();
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out
}

// --- Edges 7 to 15: the headline property -----------------------------------

/// **The session machine reaches pregame with no server, no socket and no
/// clock.** Edges 7 through 15, driven entirely by synthesised bytes.
///
/// This is the load-bearing property of the session layer. If it ever
/// needs a connection, the boundary has failed.
#[test]
fn the_link_runs_from_connect_to_pregame_over_byte_buffers() {
    let (mut session, mut peer) = keyed();

    let reply = peer.seal(login_reply(&["Test Alpha", "Test Beta"], &[1, 2, 3, 4, 5]));
    let out = session
        .handle(SessionEvent::Received(&reply))
        .expect("the login reply decodes");

    // Only `CtoA 14 {1}` answers the completion (`retail_order`).
    let status = peer.open(sends(&out)[0].clone());
    assert_eq!(status, [0x0E, 0x80, 1, 0, 0, 0], "CtoA 14 {{1}}");
    assert_eq!(sends(&out).len(), 1);
    assert_eq!(session.state(), SessionState::Pregame);

    let view = session.pregame().expect("pregame carries its view model");
    assert_eq!(view.characters().len(), 2);
    assert_eq!(view.territory(), 2, "the territory from the login AtoC 17");
    assert_eq!(view.billing(), 8, "the billing info from the login AtoC 17");
    assert_eq!(view.access_features(), &[1, 2, 3, 4, 5]);

    let first = &view.characters()[0];
    assert_eq!(first.last_outpost, 400, "decoded from the 62-byte summary");
    assert_eq!(first.level, 20);
    assert_eq!(first.campaign, 1);
    assert!(!first.is_pvp);
    assert!(!first.has_guild);
    assert_eq!(first.error, 0, "NET_SUCCESS, surfaced and not interpreted");
}

/// The roster copy the screens get after login keeps the login's chapter
/// masks and paid renames (one bought, none used: the rename shows).
/// **Fails if** the copy drops either account-level field again.
#[test]
fn the_roster_snapshot_keeps_the_chapter_masks_and_paid_renames() {
    let (mut session, mut peer) = keyed();
    let one_rename_bought = u32::from(crate::pregame::FEATURE_PAID_RENAMES) | (1 << 16);
    let reply = peer.seal(login_reply(&["Test Alpha"], &[one_rename_bought]));
    session
        .handle(SessionEvent::Received(&reply))
        .expect("the login reply decodes");
    let view = session.pregame().expect("a roster");
    assert!(view.chapter_masks().is_some() && view.rename_available());
    let copy = session.roster_snapshot().expect("a snapshot");
    assert_eq!(copy.chapter_masks(), view.chapter_masks(), "chapter masks");
    assert!(copy.rename_available(), "paid renames");
}

/// Edge 8 — the 16-byte version header, byte for byte.
#[test]
fn the_connect_header_is_the_sixteen_bytes_the_client_writes_first() {
    let mut session = Session::new(config());
    session
        .handle(SessionEvent::PortalSignedIn(signed_in()))
        .expect("accepted");
    let out = session.handle(SessionEvent::Connected).expect("accepted");
    let header = sends(&out)[0];

    assert_eq!(header.len(), 16);
    assert_eq!(&header[0..4], &0x000C_0400u32.to_le_bytes(), "magic");
    assert_eq!(&header[4..8], &BUILD_ID.to_le_bytes(), "the build id");
    assert_eq!(&header[8..12], &1u32.to_le_bytes(), "the program id");
    assert_eq!(&header[12..16], &4u32.to_le_bytes());
}

/// Edge 10 — the key frame's `byte[1]` must be `0x16`.
#[test]
fn a_server_key_frame_of_the_wrong_length_is_refused() {
    let mut session = connected(Session::new(config()));

    let mut wrong = key_frame();
    wrong[1] = 0x18;
    let err = session
        .handle(SessionEvent::Received(&wrong))
        .expect_err("a frame that does not declare 0x16 is not a key frame");
    assert!(matches!(
        err,
        SessionError::Handshake(HandshakeError::BadLength { declared: 0x18, .. })
    ));
}

/// `byte[0]` is a frame code: a key frame of either code keys the link, and no
/// code above 2 is taken.
#[test]
fn a_key_frame_of_either_code_keys_the_link_and_one_past_the_table_does_not() {
    for (code, keyed) in [(0x00, true), (0x01, true), (0x03, false), (0xAB, false)] {
        let mut session = connected(Session::new(config()));

        let mut frame = key_frame();
        frame[0] = code;
        let result = session.handle(SessionEvent::Received(&frame));
        if keyed {
            result.expect("a key frame");
            // Keyed; the login waits for `AtoC 1` (`retail_order`).
            assert_eq!(session.state(), SessionState::LinkEncrypted, "code {code}");
        } else {
            let error = result.expect_err("a code past the table");
            assert!(matches!(
                error,
                SessionError::Handshake(HandshakeError::UnknownCode { .. })
            ));
        }
    }
}

/// A server that refuses the connection says why in its raw error frame.
/// **Fails if** the number does not reach the error's text, which is what the
/// log gets.
#[test]
fn a_refusal_before_the_key_carries_its_reason() {
    let mut session = connected(Session::new(config()));

    // In two reads: the first is not yet a frame.
    let first = session
        .handle(SessionEvent::Received(&[0x02, 0x06, 0x39]))
        .expect("half a frame is not an error");
    assert!(first.is_empty());
    let error = session
        .handle(SessionEvent::Received(&[0x30, 0x00, 0x00]))
        .expect_err("a refusal");
    assert!(matches!(
        error,
        SessionError::ConnectRefused { reason: 12_345 }
    ));
    assert!(error.to_string().contains("12345"), "{error}");
}

/// The handshake frame may arrive in any number of pieces.
#[test]
fn the_key_frame_may_arrive_one_byte_at_a_time() {
    let mut session = connected(Session::new(config()));

    for byte in key_frame() {
        session
            .handle(SessionEvent::Received(&[byte]))
            .expect("a partial frame is not an error");
    }
    assert_eq!(session.state(), SessionState::LinkEncrypted);
}

/// Property 2 of the module docs: **resumable across arbitrary byte splits.**
///
/// The same login reply that works in one call works one byte at a time, and
/// produces the same view model. A decoder that kept suspended state would
/// have to be right about where it stopped; this one restarts.
#[test]
fn a_reply_split_one_byte_at_a_time_decodes_identically() {
    let (mut session, mut peer) = keyed();
    let reply = peer.seal(login_reply(&["Test Alpha", "Test Beta"], &[9]));

    for byte in reply {
        session
            .handle(SessionEvent::Received(&[byte]))
            .expect("a partial message is not an error");
    }

    assert_eq!(session.state(), SessionState::Pregame);
    let view = session.pregame().expect("reached pregame");
    assert_eq!(view.characters().len(), 2);
    assert_eq!(view.access_features(), &[9]);
}

/// **Zero characters is not an error**: the list
/// is empty, the client reaches character select, and there is no
/// network-layer complaint. A surface that renders this as a failure is wrong.
#[test]
fn an_account_with_no_characters_still_reaches_pregame() {
    let (mut session, mut peer) = keyed();
    let reply = peer.seal(login_reply(&[], &[]));

    session
        .handle(SessionEvent::Received(&reply))
        .expect("decodes");
    assert_eq!(session.state(), SessionState::Pregame);
    assert!(session.pregame().expect("pregame").characters().is_empty());
}

/// A version-6 summary decodes as the client upgrades it, and one the client cannot import (a
/// version 2, which has no filter) keeps its character with a blank summary — the session goes
/// on to pregame with all three. Synthetic bytes only. Fails when the summary error is lifted
/// again.
#[test]
fn an_old_or_unreadable_summary_does_not_end_the_session() {
    let (mut session, mut peer) = keyed();
    let record = |name: &str, version: u16| {
        let mut out = 7u16.to_le_bytes().to_vec();
        out.extend_from_slice(&LOGIN_TRANS.to_le_bytes());
        out.extend_from_slice(&[0x44; 16]);
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&wstr(name));
        let mut s = summary(401, 17, 2, false);
        s[0..2].copy_from_slice(&version.to_le_bytes());
        out.extend_from_slice(&arr(&s));
        out
    };
    let mut reply = record("Test Alpha", 8);
    reply.extend_from_slice(&record("Test Beta", 6));
    reply.extend_from_slice(&record("Test Gamma", 2));
    reply.extend_from_slice(&account_info(LOGIN_TRANS, &[]));
    reply.extend_from_slice(&error_response(LOGIN_TRANS, 0));
    session
        .handle(SessionEvent::Received(&peer.seal(reply)))
        .expect("one summary never ends the session");
    assert_eq!(session.state(), SessionState::Pregame);
    let cards = session.pregame().expect("pregame").characters();
    assert_eq!(cards.len(), 3);
    assert_eq!(
        (cards[1].last_outpost, cards[1].level),
        (401, 17),
        "v6 decoded"
    );
    assert_eq!((cards[2].last_outpost, cards[2].level), (0, 0), "v2 blank");
}

/// An 8-byte summary and a one-zero-byte summary are
/// imported by the client, not failed: their cards carry the appearance word (8
/// bytes: the leading `u32`; one zero byte: 0) and the default campaign 1,
/// where a failed record's blank card has 0. Synthetic bytes only. Fails when
/// the two length cases are removed from `CharacterSummary::parse`.
#[test]
fn a_one_or_eight_byte_summary_is_imported_not_kept_blank() {
    let (mut session, mut peer) = keyed();
    let record = |name: &str, summary: &[u8]| {
        let mut out = 7u16.to_le_bytes().to_vec();
        out.extend_from_slice(&LOGIN_TRANS.to_le_bytes());
        out.extend_from_slice(&[0x44; 16]);
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&wstr(name));
        out.extend_from_slice(&arr(summary));
        out
    };
    let appearance = 0x0058_0008u32;
    let mut eight = appearance.to_le_bytes().to_vec();
    eight.extend_from_slice(&[0xDD; 4]);
    let mut reply = record("Test Alpha", &eight);
    reply.extend_from_slice(&record("Test Beta", &[0]));
    reply.extend_from_slice(&account_info(LOGIN_TRANS, &[]));
    reply.extend_from_slice(&error_response(LOGIN_TRANS, 0));
    session
        .handle(SessionEvent::Received(&peer.seal(reply)))
        .expect("decodes");
    let cards = session.pregame().expect("pregame").characters();
    assert_eq!(cards.len(), 2);
    assert_eq!(
        (
            cards[0].appearance_word,
            cards[0].primary_profession,
            cards[0].campaign
        ),
        (appearance, 5, 1),
        "8 bytes"
    );
    assert_eq!(
        (cards[1].appearance_word, cards[1].campaign),
        (0, 1),
        "one zero byte"
    );
}

/// Property 1: **an unwanted opcode is normal traffic, not an error.**
///
/// Ten distinct `AtoC` opcodes cross this link over the login route and the
/// pregame path wants three. They are dropped and counted; the transaction's
/// completion, not the arrival of wanted messages, is what enters pregame.
#[test]
fn unwanted_opcodes_are_dropped_and_counted_rather_than_failed() {
    let (mut session, mut peer) = keyed();

    let mut reply = Vec::new();
    reply.extend_from_slice(&ping_response());
    reply.extend_from_slice(&character(LOGIN_TRANS, "Test Alpha", 400, 0));
    reply.extend_from_slice(&ping_response());
    reply.extend_from_slice(&account_info(LOGIN_TRANS, &[1]));
    reply.extend_from_slice(&ping_response());
    reply.extend_from_slice(&error_response(LOGIN_TRANS, 0));
    let reply = peer.seal(reply);

    session
        .handle(SessionEvent::Received(&reply))
        .expect("unwanted opcodes are not failures");
    assert_eq!(session.state(), SessionState::Pregame);
    assert_eq!(session.dropped_messages(), 3);
    assert_eq!(session.pregame().expect("pregame").characters().len(), 1);
}

/// A character record on a transaction the machine did not start is silently
/// discarded — no buffering and no error, which is the client's own behaviour.
#[test]
fn a_record_on_an_unknown_transaction_is_discarded() {
    let (mut session, mut peer) = keyed();

    let mut reply = character(LOGIN_TRANS.wrapping_add(50), "Test Ghost", 400, 0);
    reply.extend_from_slice(&account_info(LOGIN_TRANS, &[]));
    reply.extend_from_slice(&error_response(LOGIN_TRANS, 0));
    let reply = peer.seal(reply);

    session
        .handle(SessionEvent::Received(&reply))
        .expect("decodes");
    assert!(session.pregame().expect("pregame").characters().is_empty());
    assert_eq!(session.dropped_messages(), 1);
}

/// Edge 15 with a non-zero net error.
#[test]
fn a_refused_login_reports_its_enet_error_and_nothing_else() {
    let (mut session, mut peer) = keyed();
    let reply = peer.seal(error_response(LOGIN_TRANS, 42));

    let err = session
        .handle(SessionEvent::Received(&reply))
        .expect_err("a non-zero net error refuses the login");
    assert!(matches!(err, SessionError::LoginRefused { error: 42 }));
}

/// A login transaction that completes with no `AtoC 17` cannot produce a view
/// model, because the account-level fields would have to be fabricated.
#[test]
fn a_completion_with_no_account_info_is_refused() {
    let (mut session, mut peer) = keyed();
    let mut reply = character(LOGIN_TRANS, "Test Alpha", 400, 0);
    reply.extend_from_slice(&error_response(LOGIN_TRANS, 0));
    let reply = peer.seal(reply);

    let err = session
        .handle(SessionEvent::Received(&reply))
        .expect_err("there is nothing to build PregameCharacters from");
    assert!(matches!(err, SessionError::AccountInfoMissing));
}

// --- Edges 11, 12 and the heartbeat -----------------------------------------

// Edges 11 and 12 — `{1, 2}` in one write, then on the first `AtoC 1`
// `{0, 35, 56}` in one write with the heartbeat armed there — are pinned
// byte for byte in `tests/retail_order.rs`.

/// The heartbeat carries `{u32 timestamp}` and is not a bare opcode — the
/// "bare header" reading is Headquarter's simplification.
#[test]
fn the_heartbeat_carries_the_drivers_timestamp() {
    let (mut session, mut peer) = keyed();
    let out = session
        .handle(SessionEvent::PingDue {
            timestamp: 0x0012_3457,
        })
        .expect("a ping is produced");

    let plain = peer.open(sends(&out)[0].clone());
    assert_eq!(u16::from_le_bytes([plain[0], plain[1]]), 0x8000, "opcode 0");
    assert_eq!(
        u32::from_le_bytes([plain[2], plain[3], plain[4], plain[5]]),
        0x0012_3457,
        "the driver's clock, not this module's"
    );
}

/// A heartbeat before the link is keyed has no cipher to go out under.
#[test]
fn a_heartbeat_before_keying_is_out_of_order() {
    let mut session = Session::new(config());
    let err = session
        .handle(SessionEvent::PingDue { timestamp: 1 })
        .expect_err("there is no link yet");
    assert!(matches!(err, SessionError::OutOfOrder { .. }));
}

// --- Edges 16, 17 and 19 ----------------------------------------------------

/// An index past the list is refused, and the error carries **the index and
/// the count, never a name**.
#[test]
fn selecting_a_character_that_is_not_there_is_refused() {
    let (mut session, mut peer) = keyed();
    let reply = peer.seal(login_reply(&["Test Alpha"], &[]));
    session
        .handle(SessionEvent::Received(&reply))
        .expect("reaches pregame");

    let err = session
        .select_character(9)
        .expect_err("there is no ninth character");
    assert!(matches!(
        err,
        SessionError::NoSuchCharacter { index: 9, count: 1 }
    ));
}

/// Edge 17, and the constraint the session machine owes the surface.
///
/// The re-select `AtoC 17` is **reduced** — zero ownership words, an empty
/// access feature array — and no `AtoC 7` is re-sent. A panel repopulated
/// from the newest `AccountInfo` would show the user losing every entitlement
/// at the moment they change character. This test is that not happening.
#[test]
fn a_reselect_never_clears_the_accounts_entitlements() {
    let (mut session, mut peer) = keyed();
    let reply = peer.seal(login_reply(&["Test Alpha", "Test Beta"], &[1, 2, 3, 4, 5]));
    session
        .handle(SessionEvent::Received(&reply))
        .expect("reaches pregame");
    session.select_character(0).expect("index 0 exists");

    // The three messages that answer a `CtoA 10`, in order.
    let mut answer = email_status(SELECT_TRANS);
    answer.extend_from_slice(&account_info(SELECT_TRANS, &[]));
    answer.extend_from_slice(&error_response(SELECT_TRANS, 0));
    let answer = peer.seal(answer);

    session
        .handle(SessionEvent::Received(&answer))
        .expect("the select transaction completes");

    assert_eq!(session.state(), SessionState::Pregame, "re-entered");
    let view = session.pregame().expect("pregame");
    assert_eq!(
        view.access_features(),
        &[1, 2, 3, 4, 5],
        "the login instance's features, not the reduced one's"
    );
    assert_eq!(view.characters().len(), 2, "no AtoC 7 is re-sent");
}

// --- Character delete: `CtoA 7` → `AtoC 3` ----------------------------------

const DELETE_TRANS: u32 = 2;

/// The `wstr` of a `{u16 op, u32 trans, wstr}` send, decoded. Fixture names
/// only.
fn sent_name(plain: &[u8]) -> String {
    let units = u16::from_le_bytes([plain[6], plain[7]]);
    char::decode_utf16(
        plain[8..]
            .as_chunks::<2>()
            .0
            .iter()
            .take(usize::from(units))
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]])),
    )
    .map(|c| c.unwrap_or('?'))
    .collect()
}

/// A session in pregame over three invented characters.
fn in_pregame() -> (Session, Peer) {
    let (mut session, mut peer) = keyed();
    let reply = peer.seal(login_reply(
        &["Test Alpha", "Test Beta", "Test Gamma"],
        &[1],
    ));
    let out = session
        .handle(SessionEvent::Received(&reply))
        .expect("reaches pregame");
    open_all(&mut peer, &out);
    (session, peer)
}

/// Keeps the peer's keystream aligned past a step's sends.
fn open_all(peer: &mut Peer, out: &[Directive]) {
    for bytes in sends(out) {
        let _ = peer.open(bytes.clone());
    }
}

/// `CtoA 7` names the card by index from the private copy, on a fresh
/// transaction, and nothing changes until the reply.
#[test]
fn deleting_a_character_sends_its_name_on_opcode_seven_and_waits() {
    let (mut session, mut peer) = in_pregame();

    let out = session.delete_character(1).expect("index 1 exists");
    assert_eq!(session.state(), SessionState::CharacterDeleteSent);
    let plain = peer.open(sends(&out)[0].clone());
    assert_eq!(u16::from_le_bytes([plain[0], plain[1]]), 0x8007, "opcode 7");
    assert_eq!(
        u32::from_le_bytes([plain[2], plain[3], plain[4], plain[5]]),
        DELETE_TRANS,
        "a fresh transaction id"
    );
    assert_eq!(sent_name(&plain), "Test Beta");
    assert_eq!(plain.len(), 8 + 2 * "Test Beta".len(), "no NUL on the wire");

    assert_eq!(session.take_delete_outcome(), None, "no reply yet");
    let view = session.pregame().expect("pregame");
    assert_eq!(view.characters().len(), 3, "the card stays until the reply");
}

/// `NET_SUCCESS` removes the card and its name together, and the outcome is
/// reported once. The select that follows sends the name now at that index.
#[test]
fn a_successful_delete_removes_the_card_and_its_name() {
    let (mut session, mut peer) = in_pregame();
    let out = session.delete_character(0).expect("index 0 exists");
    let _ = peer.open(sends(&out)[0].clone());

    // The answer: AtoC 3 on the transaction, and no AtoC 7.
    let reply = peer.seal(error_response(DELETE_TRANS, 0));
    session
        .handle(SessionEvent::Received(&reply))
        .expect("the delete transaction completes");

    assert_eq!(session.state(), SessionState::Pregame);
    assert_eq!(
        session.take_delete_outcome(),
        Some(DeleteOutcome::Deleted { index: 0 })
    );
    assert_eq!(session.take_delete_outcome(), None, "taken once");
    let view = session.pregame().expect("pregame");
    let outposts: Vec<u16> = view.characters().iter().map(|c| c.last_outpost).collect();
    assert_eq!(outposts, [401, 402], "Beta and Gamma, moved down one");
    assert!(format!("{session:?}").contains("characters: 2"));

    let out = session.select_character(0).expect("index 0 exists again");
    let plain = peer.open(sends(&out)[0].clone());
    assert_eq!(
        sent_name(&plain),
        "Test Beta",
        "the names moved with the cards"
    );
    assert_eq!(
        u32::from_le_bytes([plain[2], plain[3], plain[4], plain[5]]),
        DELETE_TRANS + 1
    );
}

/// A refused delete is not terminal: the list is untouched, the error is
/// reported raw, and the machine is back in pregame for another try.
#[test]
fn a_refused_delete_changes_nothing_and_the_link_stays_up() {
    let (mut session, mut peer) = in_pregame();
    let out = session.delete_character(2).expect("index 2 exists");
    let _ = peer.open(sends(&out)[0].clone());

    let reply = peer.seal(error_response(DELETE_TRANS, 41));
    session
        .handle(SessionEvent::Received(&reply))
        .expect("a refusal is an outcome, not a SessionError");

    assert_eq!(session.state(), SessionState::Pregame);
    assert_eq!(
        session.take_delete_outcome(),
        Some(DeleteOutcome::Refused { error: 41 })
    );
    assert_eq!(session.pregame().map(|v| v.characters().len()), Some(3));
    assert!(session.delete_character(2).is_ok(), "may be asked again");
}

/// An `AtoC 3` on another transaction does not complete the delete; it is
/// dropped and counted, as on every other path.
#[test]
fn a_reply_on_another_transaction_does_not_complete_the_delete() {
    let (mut session, mut peer) = in_pregame();
    let out = session.delete_character(1).expect("index 1 exists");
    let _ = peer.open(sends(&out)[0].clone());
    let before = session.dropped_messages();

    let reply = peer.seal(error_response(DELETE_TRANS + 7, 0));
    session
        .handle(SessionEvent::Received(&reply))
        .expect("an unmatched completion is not an error");

    assert_eq!(session.state(), SessionState::CharacterDeleteSent);
    assert_eq!(session.take_delete_outcome(), None);
    assert_eq!(session.dropped_messages(), before + 1);
    assert_eq!(session.pregame().map(|v| v.characters().len()), Some(3));
}

/// A delete is asked only in pregame, of a card that exists, and nothing
/// else is asked while one is pending (the client disables its screen).
#[test]
fn a_delete_is_refused_out_of_pregame_and_past_the_list() {
    let (mut session, _peer) = keyed();
    assert!(matches!(
        session.delete_character(0),
        Err(SessionError::OutOfOrder { .. })
    ));

    let (mut session, _peer) = in_pregame();
    assert!(matches!(
        session.delete_character(3),
        Err(SessionError::NoSuchCharacter { index: 3, count: 3 })
    ));
    session.delete_character(0).expect("index 0 exists");
    assert!(matches!(
        session.delete_character(1),
        Err(SessionError::OutOfOrder { .. })
    ));
    assert!(matches!(
        session.select_character(1),
        Err(SessionError::OutOfOrder { .. })
    ));
}

/// The outcome carries an index, and neither it nor the session renders the
/// deleted name or a remaining one.
#[test]
fn an_outcome_names_no_character() {
    let (mut session, mut peer) = in_pregame();
    let out = session.delete_character(1).expect("index 1 exists");
    let _ = peer.open(sends(&out)[0].clone());
    let reply = peer.seal(error_response(DELETE_TRANS, 0));
    session
        .handle(SessionEvent::Received(&reply))
        .expect("completes");
    let outcome = session.take_delete_outcome();
    let rendered = format!("{outcome:?} {session:?}");
    assert!(!rendered.contains("Test"), "{rendered}");
}

// --- Ordering, bounds and redaction -----------------------------------------

/// The portal's two blocked cases are states the machine parks in, not
/// failures, and they carry `eden_portal`'s own value rather than a second
/// declaration of it.
#[test]
fn a_portal_block_parks_the_machine_without_failing_it() {
    let mut session = Session::new(config());
    let out = session
        .handle(SessionEvent::PortalBlocked(Blocked::ChooseGameAccount {
            count: 3,
        }))
        .expect("being blocked is not an error");

    assert!(out.is_empty());
    assert_eq!(
        session.state(),
        SessionState::PortalBlocked(Blocked::ChooseGameAccount { count: 3 })
    );

    // And the flow resumes from there when the human answers.
    session
        .handle(SessionEvent::PortalSignedIn(signed_in()))
        .expect("a blocked flow resumes");
    assert_eq!(session.state(), SessionState::LinkConnecting);
}

/// Bytes before there is a link are out of order rather than silently
/// buffered.
#[test]
fn bytes_before_the_connection_are_out_of_order() {
    let mut session = Session::new(config());
    let err = session
        .handle(SessionEvent::Received(&[0u8; 4]))
        .expect_err("there is no link");
    assert!(matches!(err, SessionError::OutOfOrder { .. }));
}

/// The retained remainder is **one incomplete message**, which is what makes
/// [`MAX_MESSAGE_BYTES`] a backstop rather than a live limit.
///
/// A near-maximal `AtoC 4 StringResponse` is fed with its payload cut in half.
/// The machine holds it, reports nothing, and completes it when the rest
/// arrives — and the largest such remainder is bounded by the recv table's
/// largest reserve, an order of magnitude under the backstop.
///
/// **The `Desynchronised` path itself has no test, deliberately**: nothing a
/// server can send reaches it while 4,096 bytes is the largest reserve in the
/// table. Writing a test that appeared to cover it would mean fabricating a
/// message the decoder does not admit.
#[test]
fn a_truncated_message_is_retained_and_completed() {
    let (mut session, mut peer) = keyed();

    // `{u16 opcode = 4, u32 trans, u16 units, units * 2 bytes}`. 2,000 units
    // is just under `atoc`'s 2,048-unit bound for this field.
    let units = 2_000usize;
    let mut whole = 4u16.to_le_bytes().to_vec();
    whole.extend_from_slice(&LOGIN_TRANS.to_le_bytes());
    whole.extend_from_slice(&u16::try_from(units).unwrap_or(0).to_le_bytes());
    // 'a' repeated: well-formed UTF-16 with no surrogates.
    for _ in 0..units {
        whole.extend_from_slice(&u16::from(b'a').to_le_bytes());
    }
    assert!(
        whole.len() < MAX_MESSAGE_BYTES,
        "the largest registered message is far under the backstop"
    );

    // Split mid-payload: the header is 8 bytes and the payload is 4,000.
    let half = units;
    let sealed = peer.seal(whole);
    session
        .handle(SessionEvent::Received(&sealed[..half]))
        .expect("half a message is not an error");
    assert_eq!(session.dropped_messages(), 0, "nothing has decoded yet");

    session
        .handle(SessionEvent::Received(&sealed[half..]))
        .expect("the rest completes it");
    assert_eq!(
        session.dropped_messages(),
        1,
        "one message, decoded once and dropped as unwanted"
    );
}

/// A malformed summary no longer fails the record (the
/// character is kept with a blank summary, as the client keeps a record it
/// cannot import), and **the summary's error names no character**.
///
/// A character name must never reach an error string. This
/// asserts the property on the one error path that has a name in scope.
#[test]
fn no_error_on_the_character_path_carries_a_name() {
    let (mut session, mut peer) = keyed();

    let mut bad = 7u16.to_le_bytes().to_vec();
    bad.extend_from_slice(&LOGIN_TRANS.to_le_bytes());
    bad.extend_from_slice(&[0x44; 16]);
    bad.extend_from_slice(&0u32.to_le_bytes());
    bad.extend_from_slice(&wstr("Test Secret"));
    // Version 8 needs its fixed head (37 bytes) at least; this is 30.
    let mut short = vec![0u8; 30];
    short[0..2].copy_from_slice(&8u16.to_le_bytes());
    bad.extend_from_slice(&arr(&short));
    let bad = peer.seal(bad);

    session
        .handle(SessionEvent::Received(&bad))
        .expect("a 30-byte version-8 summary keeps its record");
    let err = eden_account::msg::CharacterSummary::parse(&short)
        .expect_err("a 30-byte version-8 summary is not a summary");
    let rendered = format!("{err} {err:?}");
    assert!(
        !rendered.contains("Test Secret"),
        "no error may quote a character name"
    );
}

/// `Session`'s own `Debug` cannot print the names it holds in the clear.
#[test]
fn the_sessions_debug_holds_no_character_name() {
    let (mut session, mut peer) = keyed();
    let reply = peer.seal(login_reply(&["Test Secret"], &[]));
    session
        .handle(SessionEvent::Received(&reply))
        .expect("reaches pregame");

    let rendered = format!("{session:?}");
    assert!(!rendered.contains("Test Secret"));
    assert!(
        rendered.contains("characters: 1"),
        "the count is renderable"
    );
}

/// A `Directive` renders a length, never a payload — the login send is the
/// bearer token and the account identifier under RC4.
#[test]
fn a_send_directive_renders_no_bytes() {
    let rendered = format!("{:?}", Directive::Send(vec![1, 2, 3]));
    assert_eq!(rendered, "Send(3 bytes)");
}

/// `LinkConfig`'s `Debug` prints the build id and nothing else — the exponent,
/// the OS-scope names and the machine id are all redacted types, and the key
/// blob is 136 bytes that belong in no log line.
#[test]
fn the_link_config_renders_nothing_sensitive() {
    let rendered = format!("{:?}", config());
    assert!(rendered.contains("38881"));
    assert!(!rendered.contains("Wyatt"));
}

// --- What this suite cannot establish ---------------------------------------

/// **Four things only a live server can settle.** Asserts nothing.
///
/// 1. That `AtoC 3` ends the *login* transaction is assumed.
/// 2. Whether `CtoA 1` and `CtoA 2` are required before `CtoA 56`; they are sent
///    because retail sends them.
/// 3. Whether the server rejects a build id it does not recognise. The expected
///    first failure is a reset *before* the DH exchange, and it must not be
///    mistaken for a crypto bug.
/// 4. Whether the placeholder `userName` / `computerName` pass. Assumed from
///    Headquarter: the server does not validate them.
#[test]
fn what_only_a_live_server_can_prove() {}

/// A card's beta modes are the summary's three bits on the
/// badge word (Dhuum `+0x1c` bit 15 → `0x1`, Melandru `+0x1e` bit 1 → `0x2`,
/// Reforged `+0x1e` bit 0 → `0x4`), each alone. Fails when Melandru and
/// Reforged are passed the other way round.
#[test]
fn a_cards_beta_modes_come_from_its_summary() {
    use crate::qol::beta_modes::BetaModes;
    let modes = |set: fn(&mut Vec<u8>)| {
        let mut bytes = summary(449, 20, 1, false);
        set(&mut bytes);
        Session::card("Synthetic Modes", 0, &bytes)
            .expect("a version-8 summary")
            .beta_modes
    };
    assert_eq!(modes(|_| {}), BetaModes::NONE);
    assert_eq!(modes(|b| b[0x1d] |= 0x80), BetaModes(0x1));
    assert_eq!(modes(|b| b[0x1e] |= 0x2), BetaModes(0x2));
    assert_eq!(modes(|b| b[0x1e] |= 0x1), BetaModes(0x4));
}
