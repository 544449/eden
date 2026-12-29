use super::{
    Action, CTOS_ACK_AGGREGATE, CTOS_READY_TO_PLAY, CTOS_REQUEST_LANGUAGE, Event, GameSession,
    GameSessionConfig, GameSessionError, Phase, STOC_ENTER_WORLD, STOC_LOAD_MAP, STOC_MAP_DATA,
    STOC_START_LOCATION, sequencing_opcodes,
};
use crate::game::connect::GameConnectHeader;
use crate::game::ctos::{CTOS_VIEW_RESUMED, CTOS_VIEW_STALLED};
use crate::game::descriptor::{Descriptor, FieldKind};
use crate::game::encode::PROVENANCE_MASK;
use crate::game::error::GameDecodeError;
use crate::game::opcode::{CtosOpcode, StocOpcode};
use crate::game::table::RECV_TABLE;

fn config() -> GameSessionConfig {
    GameSessionConfig::new(
        GameConnectHeader {
            build_id: crate::game::build::BUILD_38833,
            world_id: 3,
            map_id: 449,
            player_hash: 0x1234_5678,
            account_uuid: [0xA1; 16],
            character_uuid: [0xB2; 16],
            unknown0: 0,
            unknown1: 0,
        },
        vec![0xAB; 64],
    )
}

fn key_frame() -> Vec<u8> {
    let mut frame = vec![0x00, 0x16];
    frame.extend_from_slice(&[0x77; 20]);
    frame
}

/// Drives a session to `InstanceHead`, returning it and the actions.
fn keyed() -> GameSession {
    let mut session = GameSession::new(config()).expect("a known build");
    session.handle(Event::Connected).expect("connect");
    session
        .handle(Event::Received(&key_frame()))
        .expect("the key frame");
    session
}

// --- Synthetic wire builders. ----

/// The opening set, **as four separate messages in order**.
///
/// Kept separate rather than pre-joined because the claim under test is
/// *which* of them triggers `CtoS 145`, and a joined buffer cannot express
/// it — see `only_the_last_message_of_the_opening_set_triggers_the_request`.
fn opening_set_messages() -> [Vec<u8>; 4] {
    // 380 ChapterMask, 390 ConfigEnd, 381 Character, 409 MapData. Every
    // body comes from `RECV_TABLE`'s own row except 381's, which carries a
    // three-unit name so the fixture is not all zeros.
    let mut character = super::STOC_CHARACTER.to_le_bytes().to_vec();
    character.extend_from_slice(&3u16.to_le_bytes());
    for unit in "Eve".encode_utf16() {
        character.extend_from_slice(&unit.to_le_bytes());
    }
    [
        body_of(super::STOC_CHAPTER_MASK),
        body_of(super::STOC_CONFIG_END),
        character,
        body_of(STOC_MAP_DATA),
    ]
}

fn opening_set() -> Vec<u8> {
    opening_set_messages().concat()
}

/// One whole message: the opcode word, then the fewest bytes its own
/// `RECV_TABLE` row can consume.
fn body_of(opcode: u16) -> Vec<u8> {
    let mut wire = opcode.to_le_bytes().to_vec();
    if let Some(row) = RECV_TABLE.get(usize::from(opcode)) {
        wire.extend_from_slice(&zeros_for(row.fields()));
    }
    wire
}

/// The fewest wire bytes a descriptor list can consume, all zero.
///
/// Bodies are derived from `RECV_TABLE`'s own rows rather than written by
/// hand: a fixture can answer nothing at all and still pass every byte
/// assertion, and a hand-written body would go
/// on passing if the row it claims to follow changed underneath it.
///
/// Substitute `count = 0` in every variable field
/// and a message has an exact static minimum.
fn zeros_for(fields: &[u32]) -> Vec<u8> {
    let mut out = Vec::new();
    for &raw in fields {
        let descriptor = Descriptor::new(raw);
        let param = usize::try_from(descriptor.param()).unwrap_or(0);
        let bytes = match descriptor.kind() {
            // One 32-bit slot, or one 32-bit component.
            Some(FieldKind::Dword | FieldKind::Vec1) => 4,
            Some(FieldKind::Vec2) => 8,
            Some(FieldKind::Vec3) => 12,
            // An integer packed to `param` wire bytes; a blob of `param`
            // raw bytes. Both are exactly `param` on the wire.
            Some(FieldKind::Int | FieldKind::Blob) => param,
            // A `u16` zero count -- an element count for an array, a unit
            // count for a string. Both leave the payload empty.
            Some(FieldKind::ArrayHeader | FieldKind::WStr) => 2,
            // A `u8` zero repeat count.
            Some(FieldKind::Repeat) => 1,
            // Array data is consumed entirely by its preceding header, and
            // an unknown type code contributes nothing (no row of the
            // table carries one -- `descriptor.rs` validates them all).
            Some(FieldKind::ArrayData) | None => 0,
            // **No catch-all.** `#[non_exhaustive]` binds downstream crates
            // only, and `FieldKind` is defined in this one (`descriptor.rs`),
            // so this match is exhaustive and a kind added later fails to
            // compile here.
        };
        out.extend(std::iter::repeat_n(0u8, bytes));
    }
    out
}

fn start_location() -> Vec<u8> {
    let mut wire = STOC_START_LOCATION.to_le_bytes().to_vec();
    wire.extend_from_slice(&0u32.to_le_bytes());
    wire
}

fn load_map(map_file_id: u32, x: f32, y: f32, plane: u16) -> Vec<u8> {
    let mut wire = STOC_LOAD_MAP.to_le_bytes().to_vec();
    wire.extend_from_slice(&map_file_id.to_le_bytes());
    wire.extend_from_slice(&x.to_le_bytes());
    wire.extend_from_slice(&y.to_le_bytes());
    wire.extend_from_slice(&plane.to_le_bytes());
    wire.push(0);
    wire.push(0);
    wire.extend_from_slice(&[0u8; 8]);
    wire
}

fn enter_world() -> Vec<u8> {
    STOC_ENTER_WORLD.to_le_bytes().to_vec()
}

/// A session in [`Phase::SpawnRequested`]: `427` is in, `405` is not. The
/// wire delivers the asset manifest here.
fn loading() -> GameSession {
    let mut session = keyed();
    session
        .handle(Event::Received(&opening_set()))
        .expect("open");
    session
        .handle(Event::Received(&start_location()))
        .expect("start");
    assert_eq!(session.phase(), Phase::SpawnRequested);
    session
}

fn sent(actions: &[Action]) -> Vec<Vec<u8>> {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::Send(b) => Some(b.clone()),
            _ => None,
        })
        .collect()
}

/// Catches a transposed or drifted opcode constant — the defect that would
/// advance the wrong phase silently, since every number here is a bare `u16`
/// with nothing else tying it to a message.
///
/// Fails if `RECV_TABLE` is regenerated with a changed name, or if a constant
/// is renumbered. It is not a restatement of the constants: the right-hand side
/// comes from the generated table and the left from this module. They have
/// independent sources.
#[test]
fn every_sequencing_opcode_matches_its_rows_name() {
    for (opcode, expected) in sequencing_opcodes() {
        let row = RECV_TABLE
            .get(usize::from(opcode))
            .expect("every sequencing opcode is inside the table");
        assert_eq!(row.name(), expected, "opcode {opcode}");
        assert!(row.is_registered(), "opcode {opcode} is registered");
        assert!(row.is_decodable(), "opcode {opcode} has a field list");
    }
}

/// Catches the whole sequencing contract in one pass: the wrong message
/// triggering a send, a send in the wrong phase, a phase that does not advance,
/// and a `LoadMap` payload read from the wrong fields.
///
/// The expected order is the one the module docs give.
#[test]
fn the_load_sequence_runs_from_the_key_frame_to_enter_world() {
    let mut session = keyed();
    assert_eq!(session.phase(), Phase::InstanceHead);
    assert_eq!(session.map_load(), None);

    // The opening set. Only its LAST message elicits anything.
    let actions = session
        .handle(Event::Received(&opening_set()))
        .expect("open");
    assert_eq!(session.phase(), Phase::ItemStream);
    let out = sent(&actions);
    assert_eq!(out.len(), 1, "exactly one CtoS, not one per message");
    assert_eq!(
        u16::from_le_bytes([out[0][0], out[0][1]]),
        CTOS_REQUEST_LANGUAGE | PROVENANCE_MASK
    );
    assert_eq!(out[0].len(), 4, "opcode word plus two u8 fields");

    // 427 elicits the spawn request -- the message that matters.
    let actions = session
        .handle(Event::Received(&start_location()))
        .expect("start location");
    assert_eq!(session.phase(), Phase::SpawnRequested);
    let out = sent(&actions);
    assert_eq!(
        out,
        vec![
            (CTOS_ACK_AGGREGATE | PROVENANCE_MASK)
                .to_le_bytes()
                .to_vec()
        ],
        "CtoS 136 is its opcode word and nothing else"
    );

    // 405 LoadMap: the map and the spawn point.
    let actions = session
        .handle(Event::Received(&load_map(214_476, -8329.79, 14504.88, 0)))
        .expect("load map");
    assert_eq!(session.phase(), Phase::MapLoaded);
    let load = session.map_load().expect("the map load");
    assert_eq!(load.map_file_id, 214_476);
    let (x, y) = load.spawn();
    assert!((x - -8329.79).abs() < 0.01, "{x}");
    assert!((y - 14504.88).abs() < 0.01, "{y}");
    assert_eq!(
        u16::from_le_bytes([sent(&actions)[0][0], sent(&actions)[0][1]]),
        CTOS_READY_TO_PLAY | PROVENANCE_MASK
    );
    // `{blob(16), u8}`: 19 wire bytes, 24 unpacked.
    assert_eq!(sent(&actions)[0].len(), 19, "CtoS 144's wire length");

    // 398 EnterWorld: the simulation may start.
    session
        .handle(Event::Received(&enter_world()))
        .expect("enter world");
    assert_eq!(session.phase(), Phase::InWorld);
    assert_eq!(session.unhandled(), 3, "380, 390 and 381 are not acted on");

    // The root's fieldless sends, in the world: 12 and 13 bare, nothing else.
    for opcode in [CTOS_VIEW_STALLED, CTOS_VIEW_RESUMED] {
        let actions = session.send_fieldless(opcode).expect("admitted");
        let word = (opcode | PROVENANCE_MASK).to_le_bytes().to_vec();
        assert_eq!(sent(&actions), vec![word], "CtoS {opcode}");
    }
    // Literals on purpose (pin): other CtoS numbers and an unnamed one.
    for opcode in [8u16, 9, 11, 62, 136, 0xFFFF] {
        assert!(
            matches!(
                session.send_fieldless(opcode),
                Err(GameSessionError::NotFieldless { opcode: o }) if o == opcode
            ),
            "CtoS {opcode} refused"
        );
    }
}

/// The client's game leave: `CtoS 8` alone once keyed, the phase kept
/// until the server's close; before the keys a bare disconnect; once
/// stopped, nothing.
#[test]
fn leaving_sends_ctos_8_alone_once_keyed() {
    let unkeyed = GameSession::new(config()).expect("a known build");
    assert!(matches!(unkeyed.leave().as_slice(), [Action::Disconnect]));

    let mut session = keyed();
    let actions = session.leave();
    let word = (super::CtosOpcode::GameLeave.code() | PROVENANCE_MASK)
        .to_le_bytes()
        .to_vec();
    assert_eq!(sent(&actions), vec![word], "the opcode word alone");
    assert_eq!(actions.len(), 1);
    assert_eq!(session.phase(), Phase::InstanceHead, "until the close");

    session
        .handle(Event::Disconnected)
        .expect("the server closes");
    assert_eq!(session.phase(), Phase::Stopped);
    assert!(session.leave().is_empty());
}

/// `145` names the text language and always English audio; a change goes out
/// as `148` at once with the connection up, also before the `145`, which then
/// names the new one. Before the keys and after the close nothing goes. A
/// language never told sends nothing, and the `145` names English for it.
#[test]
fn the_load_names_the_language_and_a_change_is_told_at_once() {
    let word = |opcode: CtosOpcode| opcode.code() | PROVENANCE_MASK;
    let message = |opcode: CtosOpcode, fields: &[u8]| {
        let mut wire = word(opcode).to_le_bytes().to_vec();
        wire.extend_from_slice(fields);
        wire
    };
    let ask = |text: u8| vec![message(CtosOpcode::RequestLanguage, &[text, 0])];
    let tell = |text: u8| vec![message(CtosOpcode::SetLanguage, &[text])];
    let start = || {
        let mut config = config();
        config.language = 3;
        GameSession::new(config).expect("a known build")
    };
    let key = |session: &mut GameSession| {
        session.handle(Event::Connected).expect("connect");
        assert!(session.set_language(Some(4)).expect("keying").is_empty());
        session
            .handle(Event::Received(&key_frame()))
            .expect("the key frame");
    };
    let open = |session: &mut GameSession| {
        let actions = session.handle(Event::Received(&opening_set()));
        sent(&actions.expect("open"))
    };

    // The configured one, told before the connect and while keying.
    let mut session = start();
    session.handle(Event::Connected).expect("connect");
    session
        .handle(Event::Received(&key_frame()))
        .expect("the key frame");
    assert_eq!(open(&mut session), ask(3));
    let mut session = start();
    assert!(session.set_language(Some(9)).expect("idle").is_empty());
    key(&mut session);
    assert_eq!(open(&mut session), ask(4));

    // Told while the map loads, before and after the request.
    let mut session = start();
    key(&mut session);
    assert_eq!(sent(&session.set_language(Some(5)).expect("up")), tell(5));
    assert_eq!(open(&mut session), ask(5));
    assert_eq!(sent(&session.set_language(Some(0)).expect("up")), tell(0));
    assert!(session.set_language(None).expect("up").is_empty());
    session.handle(Event::Disconnected).expect("closed");
    assert!(session.set_language(Some(5)).expect("closed").is_empty());

    // Never told: nothing goes, and English is asked for.
    let mut session = start();
    key(&mut session);
    assert!(session.set_language(None).expect("up").is_empty());
    assert_eq!(open(&mut session), ask(0));
}

/// Catches the request being triggered by the **wrong member** of the opening
/// set.
///
/// `the_load_sequence_…` feeds all four messages in one buffer and asserts the
/// *number* of sends and the final phase, and both are invariant under which
/// member fires — one send either way, and the other three fall to the
/// unhandled counter either way.
///
/// It matters on the wire: retail sends `CtoS 145` **after** the opening set,
/// and a client that answered on the first message would be talking over a
/// server still writing it.
///
/// Fails if the trigger moves to any of the other three, and the per-message
/// delivery is what makes that observable — no assertion over a joined buffer
/// can.
#[test]
fn only_the_last_message_of_the_opening_set_triggers_the_request() {
    let messages = opening_set_messages();
    let last = messages.len().saturating_sub(1);
    for (index, message) in messages.iter().enumerate() {
        let mut session = keyed();
        // Everything before this one, so the phase is where it would be.
        for earlier in messages.get(..index).unwrap_or_default() {
            session.handle(Event::Received(earlier)).expect("earlier");
        }
        let actions = session.handle(Event::Received(message)).expect("decodes");
        let out = sent(&actions);
        if index == last {
            assert_eq!(out.len(), 1, "409 MapData must trigger CtoS 145");
            assert_eq!(
                u16::from_le_bytes([out[0][0], out[0][1]]),
                CTOS_REQUEST_LANGUAGE | PROVENANCE_MASK
            );
            assert_eq!(session.phase(), Phase::ItemStream);
        } else {
            assert!(
                out.is_empty(),
                "message {index} must trigger nothing: {out:?}"
            );
            assert_eq!(session.phase(), Phase::InstanceHead, "message {index}");
        }
    }
}

/// Catches a decoder or a sequencer that assumes messages arrive whole — the
/// ordinary case, since the sender flushes at 1460 bytes regardless of where a
/// message ends.
///
/// Fails if reassembly is dropped or if a partial message advances a phase. The
/// assertion is that *every* split gives the identical result, which no amount
/// of restating the current data can satisfy.
#[test]
fn any_split_of_the_load_sequence_yields_the_same_phases_and_sends() {
    let mut wire = Vec::new();
    wire.extend_from_slice(&opening_set());
    wire.extend_from_slice(&start_location());
    wire.extend_from_slice(&load_map(214_476, 1.0, 2.0, 5));
    wire.extend_from_slice(&enter_world());

    let mut reference: Option<(Vec<Vec<u8>>, u64)> = None;
    for cut in 0..=wire.len() {
        let mut session = keyed();
        let mut out = Vec::new();
        for chunk in [
            wire.get(..cut).unwrap_or_default(),
            wire.get(cut..).unwrap_or_default(),
        ] {
            if chunk.is_empty() {
                continue;
            }
            out.extend(sent(
                &session.handle(Event::Received(chunk)).expect("split"),
            ));
        }
        assert_eq!(session.phase(), Phase::InWorld, "cut at {cut}");
        assert_eq!(session.map_load().expect("map load").plane, 5);
        match &reference {
            None => reference = Some((out, session.unhandled())),
            Some((expected, unhandled)) => {
                assert_eq!(&out, expected, "cut at {cut}");
                assert_eq!(session.unhandled(), *unhandled, "cut at {cut}");
            }
        }
    }
}

/// Catches the "an unwanted opcode is an error" defect. The link is a
/// subscription feed, and this module acts on only twelve opcodes. A session
/// that errored, or that advanced a phase, on an unrelated message would never
/// reach a map.
///
/// Fails if an unrelated opcode is treated as fatal, or if it is silently
/// ignored without being counted — the count is what replaces a log line per
/// occurrence.
#[test]
fn an_unrelated_opcode_is_counted_and_never_advances_a_phase() {
    let mut session = keyed();
    // 366 AccessRights `{u8}` -- registered, decodable, and nothing to do
    // with the load path.
    let mut wire = 366u16.to_le_bytes().to_vec();
    wire.push(0);
    let actions = session.handle(Event::Received(&wire)).expect("decodes");
    assert!(actions.is_empty());
    assert_eq!(session.phase(), Phase::InstanceHead);
    assert_eq!(session.unhandled(), 1);
    assert_eq!(session.decoded(), 1);
}

/// Catches a marker acted on out of phase — a `405 LoadMap` arriving before a
/// spawn was requested must not populate the map load, because a caller would
/// then load a map the session never asked for.
///
/// Fails if `apply`'s phase guards are dropped. It is not a restatement: it
/// asserts the *absence* of a transition the happy-path test asserts the
/// presence of.
#[test]
fn a_marker_arriving_out_of_phase_is_counted_not_acted_on() {
    let mut session = keyed();
    let actions = session
        .handle(Event::Received(&load_map(999, 0.0, 0.0, 0)))
        .expect("decodes");
    assert!(actions.is_empty(), "no CtoS 144 for an unrequested LoadMap");
    assert_eq!(session.map_load(), None);
    assert_eq!(session.phase(), Phase::InstanceHead);
    assert_eq!(session.unhandled(), 1);
}

/// `408`, `406` and `407` are counted and nothing more, however many arrive:
/// the map join above the session assembles them. **Fails if** the session
/// stops on a long manifest or answers one.
#[test]
fn the_asset_manifest_is_counted_and_never_stops_the_session() {
    let mut chunk = StocOpcode::ManifestChunk.code().to_le_bytes().to_vec();
    chunk.extend_from_slice(&1024u16.to_le_bytes());
    chunk.extend_from_slice(&[0xAA; 1024]);
    let open = body_of(StocOpcode::ManifestPhase.code());
    let done = body_of(StocOpcode::ManifestComplete.code());

    let mut session = loading();
    let counted = session.unhandled();
    for _ in 0..100 {
        for wire in [&open, &chunk, &done] {
            let actions = session.handle(Event::Received(wire)).expect("counted");
            assert!(actions.is_empty(), "{actions:?}");
        }
    }
    assert_eq!(session.phase(), Phase::SpawnRequested);
    assert_eq!(session.unhandled(), counted.saturating_add(300));
}

/// Catches the two error paths no other test reaches - both on untrusted input,
/// which is where an untested branch costs most.
///
/// Fails if `on_received`'s `Connecting`/`Stopped` arm stops refusing, or if
/// `on_connected` stops guarding.
#[test]
fn bytes_before_a_connection_and_a_second_connect_are_out_of_order() {
    // Bytes with no connection: nothing has been sent, so there is no
    // handshake to resume and no cipher to read them with.
    let mut session = GameSession::new(config()).expect("a known build");
    assert_eq!(session.phase(), Phase::Connecting);
    let err = session.handle(Event::Received(&[0x00, 0x16]));
    assert!(
        matches!(err, Err(GameSessionError::OutOfOrder { .. })),
        "{err:?}"
    );
    assert_eq!(session.phase(), Phase::Stopped);

    // A second `Connected` would re-send the connect header mid-session.
    let mut session = keyed();
    let err = session.handle(Event::Connected);
    assert!(
        matches!(err, Err(GameSessionError::OutOfOrder { .. })),
        "{err:?}"
    );
    assert_eq!(session.phase(), Phase::Stopped);
}

/// Catches a socket close that leaves the session live - a driver would go on
/// pumping actions into a dead connection.
///
/// Fails if `Disconnected` stops setting [`Phase::Stopped`], and the second
/// half fails if a stopped session accepts bytes again.
#[test]
fn a_socket_close_stops_the_session_from_any_phase() {
    for mut session in [
        GameSession::new(config()).expect("a known build"),
        keyed(),
        loading(),
    ] {
        let actions = session.handle(Event::Disconnected).expect("disconnect");
        assert!(actions.is_empty(), "nothing to send into a closed socket");
        assert_eq!(session.phase(), Phase::Stopped);
        // And it stays stopped.
        let err = session.handle(Event::Received(&[0x00]));
        assert!(
            matches!(err, Err(GameSessionError::OutOfOrder { .. })),
            "{err:?}"
        );
    }
}

/// Catches a driver-facing mislabelling that is silent and unrecoverable: the
/// connect header and the Diffie-Hellman frame go out **before any cipher
/// exists**, so emitting them as `Send` would have a driver encrypt them and
/// desynchronise the handshake.
///
/// Fails if either pre-key write is emitted as `Send`, or if a post-key write
/// is emitted as `SendClear`.
#[test]
fn pre_key_writes_are_clear_and_post_key_writes_are_not() {
    let mut session = GameSession::new(config()).expect("a known build");
    let actions = session.handle(Event::Connected).expect("connect");
    assert!(
        actions.iter().all(|a| matches!(a, Action::SendClear(_))),
        "{actions:?}"
    );
    assert_eq!(actions.len(), 2, "the header and the DH frame");
    let Action::SendClear(header) = &actions[0] else {
        panic!("{actions:?}")
    };
    assert_eq!(header.len(), 64);
    let Action::SendClear(frame) = &actions[1] else {
        panic!("{actions:?}")
    };
    assert_eq!(frame.len(), 66, "L + 2, one-byte length");

    session
        .handle(Event::Received(&key_frame()))
        .expect("key frame");
    let actions = session
        .handle(Event::Received(&opening_set()))
        .expect("open");
    assert!(
        actions.iter().all(|a| !matches!(a, Action::SendClear(_))),
        "{actions:?}"
    );
}

/// Catches losing the ciphertext that shares a socket read with the key frame —
/// the server does not wait for the client's next send, so dropping the tail
/// loses the first messages of the instance and the RC4 keystream position with
/// them.
///
/// Fails if the tail is dropped or if the frame's own 22 bytes are included in
/// it.
#[test]
fn ciphertext_arriving_behind_the_key_frame_is_handed_back() {
    let mut session = GameSession::new(config()).expect("a known build");
    session.handle(Event::Connected).expect("connect");
    let mut wire = key_frame();
    wire.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
    let actions = session.handle(Event::Received(&wire)).expect("key frame");
    let [Action::ServerKey { mask, tail }] = actions.as_slice() else {
        panic!("{actions:?}")
    };
    assert_eq!(*mask, [0x77; 20]);
    assert_eq!(tail, &[0xDE, 0xAD, 0xBE, 0xEF]);
    assert_eq!(session.phase(), Phase::InstanceHead);
}

/// Catches the one thing standing between the handshake accumulator and an
/// unbounded buffer.
///
/// The module argues that no bound is needed **because** a length byte
/// other than `0x16` is refused on the push that carries it, so only a
/// prefix of the single 22-byte frame is ever retained. If that check were
/// relaxed — to a range, or to "at least two bytes" — a peer could declare
/// `0xff` and stream forever into a `Vec`, and **nothing else in this
/// module would notice**: the stream decoder's bound never sees a byte.
///
/// Fails if the length check is widened, and the second half fails if a `0x16`
/// frame stops being reassembled across splits. It is not a restatement of the
/// current behaviour: it asserts a refusal *on the first push*, which is a
/// stronger claim than "eventually errors".
#[test]
fn a_key_frame_declaring_the_wrong_length_is_refused_on_arrival() {
    for bad in [0x00u8, 0x01, 0x15, 0x17, 0xff] {
        let mut session = GameSession::new(config()).expect("a known build");
        session.handle(Event::Connected).expect("connect");
        // Two bytes only: the refusal must not wait for a payload.
        let err = session.handle(Event::Received(&[0x00, bad]));
        assert!(
            matches!(err, Err(GameSessionError::HandshakeFrame)),
            "declared {bad:#x}: {err:?}"
        );
        assert_eq!(session.phase(), Phase::Stopped, "declared {bad:#x}");
    }

    // And the one legal length is reassembled across every split, so the
    // strictness above costs nothing.
    let frame = key_frame();
    for cut in 0..=frame.len() {
        let mut session = GameSession::new(config()).expect("a known build");
        session.handle(Event::Connected).expect("connect");
        let mut keyed = false;
        for chunk in [
            frame.get(..cut).unwrap_or_default(),
            frame.get(cut..).unwrap_or_default(),
        ] {
            if chunk.is_empty() {
                continue;
            }
            for action in session.handle(Event::Received(chunk)).expect("split") {
                if let Action::ServerKey { mask, tail } = action {
                    assert_eq!(mask, [0x77; 20], "cut at {cut}");
                    assert!(tail.is_empty(), "cut at {cut}");
                    assert!(!keyed, "keyed twice at cut {cut}");
                    keyed = true;
                }
            }
        }
        assert!(keyed, "cut at {cut}");
        assert_eq!(session.phase(), Phase::InstanceHead, "cut at {cut}");
    }
}

/// Catches a registered opcode being fatal (every one decodes, and an unhandled
/// one is counted), and an unregistered one being anything but its own
/// distinguishable error.
///
/// Fails if the variant is flattened, and the phase assertion fails if an
/// undecodable message is treated as skippable — which it cannot be, there
/// being no length prefix.
#[test]
fn an_unregistered_opcode_is_distinguishable_and_fatal() {
    let mut session = keyed();
    // 318, adding an inventory: registered and decodable, so it is counted, not
    // fatal.
    let mut wire = 318u16.to_le_bytes().to_vec();
    wire.extend_from_slice(&[0; 9]);
    session.handle(Event::Received(&wire)).expect("318 decodes");
    assert_eq!(session.unhandled(), 1);
    assert_eq!(session.last_opcode(), Some(318), "the suspect if 330 fails");
    // 330 is one of the five numbers no block registers: fatal here as in the
    // client.
    let err = session.handle(Event::Received(&330u16.to_le_bytes()));
    assert!(
        matches!(
            err,
            Err(GameSessionError::Decode(
                GameDecodeError::UnregisteredOpcode { opcode: 330 }
            ))
        ),
        "{err:?}"
    );
    if let Err(GameSessionError::Decode(decode)) = err {
        assert_eq!(decode.opcode(), Some(330), "loud: the opcode is carried");
    }
    assert_eq!(session.phase(), Phase::Stopped);
}

/// Catches a `Debug` that prints the account or character GUID. They cross this
/// wire **in the clear before any cipher exists**, so an action formatted into
/// a log line is the one place nothing else would protect them; the same for
/// the 20 bytes of key material.
///
/// Fails if `Action`'s `Debug` is derived.
#[test]
fn no_action_debug_prints_key_material_or_a_guid() {
    let mut session = GameSession::new(config()).expect("a known build");
    let actions = session.handle(Event::Connected).expect("connect");
    let printed = format!("{actions:?}");
    assert!(!printed.contains("161"), "{printed}");
    assert!(!printed.contains("178"), "{printed}");
    assert!(printed.contains("SendClear(64 bytes)"), "{printed}");

    session
        .handle(Event::Received(&key_frame()))
        .expect("key frame");
    let printed = format!(
        "{:?}",
        Action::ServerKey {
            mask: [0x77; 20],
            tail: Vec::new()
        }
    );
    assert!(!printed.contains("119"), "{printed}");
    assert!(printed.contains("[redacted]"), "{printed}");
}

/// Catches the second-instance defect: the whole `380 … 398` sequence is
/// replayed on the same connection after a zone-out, and a session that let the
/// wire replace `map_load` would change the map under a caller that had begun
/// loading it.
///
/// Fails if the guard on `Phase::SpawnRequested` is dropped, or if
/// `reset_instance` does not clear the previous instance's state.
#[test]
fn a_second_instance_needs_an_explicit_reset() {
    let mut session = keyed();
    session
        .handle(Event::Received(&opening_set()))
        .expect("open");
    session
        .handle(Event::Received(&start_location()))
        .expect("start");
    session
        .handle(Event::Received(&load_map(111, 0.0, 0.0, 0)))
        .expect("load");
    session
        .handle(Event::Received(&enter_world()))
        .expect("enter");
    assert_eq!(session.phase(), Phase::InWorld);

    // The wire alone must not replace it.
    session
        .handle(Event::Received(&load_map(222, 0.0, 0.0, 0)))
        .expect("second");
    assert_eq!(session.map_load().expect("first").map_file_id, 111);

    session.reset_instance();
    assert_eq!(session.map_load(), None);
    assert_eq!(session.phase(), Phase::InstanceHead);
}

/// `397 Disconnect` and `421 Redirect` both mean this connection is over:
/// continuing to sequence on it would send messages into a closed socket. On a
/// redirect retail says `CtoS 8` on the old connection before the next join;
/// on a `397` it does not.
///
/// Fails if either opcode falls through to the `Other` arm, `421` falls back
/// to `397`'s, or the close comes before the leave.
#[test]
fn a_server_disconnect_or_redirect_stops_the_session() {
    let leave = super::super::ctos::encode_disconnect(config().provenance);
    for opcode in [super::STOC_DISCONNECT, super::STOC_REDIRECT] {
        let mut session = keyed();
        let row = RECV_TABLE[usize::from(opcode)];
        let mut wire = opcode.to_le_bytes().to_vec();
        wire.extend_from_slice(&zeros_for(row.fields()));
        let actions = session.handle(Event::Received(&wire)).expect("decodes");
        match actions.as_slice() {
            [Action::Send(bytes), Action::Disconnect] if opcode == super::STOC_REDIRECT => {
                assert_eq!(bytes, &leave);
            }
            [Action::Disconnect] if opcode == super::STOC_DISCONNECT => {}
            other => panic!("{opcode}: {other:?}"),
        }
        assert_eq!(session.phase(), Phase::Stopped, "{opcode}");
    }
}

/// Catches a session that answers or fails on what shares a read with the
/// `421`: the `153` behind it is still shown, the ping is not answered after
/// the close, and an opcode that does not decode is no error there.
///
/// Fails if `drain` applies messages once stopped.
#[test]
fn messages_behind_a_redirect_are_shown_but_not_acted_on() {
    let mut session = keyed();
    let mut wire = Vec::new();
    for opcode in [super::STOC_REDIRECT, super::STOC_PING_REQUEST, 153] {
        wire.extend_from_slice(&opcode.to_le_bytes());
        wire.extend_from_slice(&zeros_for(RECV_TABLE[usize::from(opcode)].fields()));
    }
    // 474 is registered by no block.
    wire.extend_from_slice(&474u16.to_le_bytes());
    let mut seen = Vec::new();
    let actions = session
        .handle_observed(Event::Received(&wire), &mut |m| seen.push(m.opcode()))
        .expect("the redirect stands");
    assert!(
        matches!(actions.as_slice(), [Action::Send(_), Action::Disconnect]),
        "{actions:?}"
    );
    assert_eq!(seen, [super::STOC_REDIRECT, super::STOC_PING_REQUEST, 153]);
    assert_eq!(session.phase(), Phase::Stopped);
}

/// Catches the visitor skipping a message, reordering them, or seeing only the
/// ones the machine acts on.
///
/// Fails if `observe` is called after `classify` returns early, or only from
/// the handled arms.
#[test]
fn the_visitor_sees_every_message_in_wire_order() {
    let mut session = keyed();
    let mut wire = Vec::new();
    for message in opening_set_messages() {
        wire.extend(message);
    }
    let mut seen = Vec::new();
    session
        .handle_observed(Event::Received(&wire), &mut |m| seen.push(m.opcode()))
        .expect("the opening set");
    assert_eq!(seen, [380, 390, 381, 409], "handled and unhandled alike");
}

/// Catches `StoC 12` going unanswered, answered with anything but `CtoS 9
/// {rate, gamepad}`, or a move order outside the world.
///
/// Fails if the ping arm falls to `Other` or `move_to` stops checking the
/// phase.
#[test]
fn a_server_ping_is_answered_and_a_move_needs_the_world() {
    let point = crate::game::typed::Coord { x: 1.0, y: 2.0 };
    let mut session = keyed();
    let actions = session
        .handle(Event::Received(&12u16.to_le_bytes()))
        .expect("12 decodes");
    let mut reply = (crate::game::ctos::CTOS_PING_REPLY | PROVENANCE_MASK)
        .to_le_bytes()
        .to_vec();
    reply.extend_from_slice(&40u32.to_le_bytes());
    reply.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(sent(&actions), [reply], "the handler's own fallback");
    assert_eq!(session.unhandled(), 0, "12 is acted on");
    assert!(matches!(
        session.move_to(point, 0),
        Err(GameSessionError::OutOfOrder { .. })
    ));
    assert!(matches!(
        session.send_fieldless(CTOS_VIEW_STALLED),
        Err(GameSessionError::OutOfOrder { .. })
    ));
    assert_eq!(
        session.phase(),
        Phase::InstanceHead,
        "refusals change nothing"
    );
}

/// Catches a chat line sent outside the world, or in the world as anything but
/// `CtoS 100 {agent, text}` — the encoder's own bytes.
///
/// Fails if `send_chat` stops checking the phase or passes another agent or
/// text to the encoder.
#[test]
fn a_chat_line_needs_the_world_and_is_ctos_100() {
    let text: Vec<u16> = "!hi".encode_utf16().collect();
    assert!(matches!(
        keyed().send_chat(0, &text),
        Err(GameSessionError::OutOfOrder { .. })
    ));
    let mut session = loading();
    session
        .handle(Event::Received(&load_map(1, 0.0, 0.0, 0)))
        .expect("load");
    session
        .handle(Event::Received(&enter_world()))
        .expect("enter");
    let actions = session.send_chat(7, &text).expect("in the world");
    let want = crate::game::chat::send::encode_chat_send(7, &text, true).expect("short");
    assert_eq!(sent(&actions), [want]);
    assert!(matches!(
        session.send_chat(0, &[0x41; 0x8a]),
        Err(GameSessionError::Encode(_))
    ));
}

/// Catches the hardware and platform reports going out at the wrong point, in
/// the wrong order, in the clear, or when not configured.
///
/// Fails if they are sent before `ServerKey` (a driver would write them
/// unenciphered) or at all without a configuration.
#[test]
fn the_reports_follow_the_key_frame_only_when_configured() {
    use crate::game::ctos::{HardwareReport, PlatformReport};

    let mut plain = GameSession::new(config()).expect("a known build");
    plain.handle(Event::Connected).expect("connect");
    let actions = plain.handle(Event::Received(&key_frame())).expect("key");
    assert_eq!(actions.len(), 1, "no reports without a configuration");

    let mut cfg = config();
    cfg.hardware_report = Some(HardwareReport {
        session_guid: [1; 16],
        os_version: [0, 0, 0],
        cpu_vendor: [0x41; 12],
        words: [0; 7],
        adapter: vec![],
        driver: vec![],
    });
    cfg.platform_report = Some(PlatformReport {
        session_guid: [1; 16],
        device_type: 0,
        gamepad_count: 0,
        ram_mb: 0,
        cpu_count: 0,
        os_name: vec![],
        client_version: vec![],
    });
    let mut session = GameSession::new(cfg).expect("a known build");
    session.handle(Event::Connected).expect("connect");
    let actions = session.handle(Event::Received(&key_frame())).expect("key");
    assert!(matches!(actions.first(), Some(Action::ServerKey { .. })));
    let opcodes: Vec<u16> = sent(&actions)
        .iter()
        .map(|b| u16::from_le_bytes([b[0], b[1]]) & !PROVENANCE_MASK)
        .collect();
    assert_eq!(opcodes, [10, 11], "10 then 11, both enciphered sends");
}

/// `405`'s fields after its opcode: id 156 827, spawn, plane 4, facing
/// `0x7F`, byte 5 — and the eight server-time bytes, kept apart because
/// `420` puts its name between the two.
fn load_fields() -> (Vec<u8>, [u8; 8]) {
    let mut head = 156_827u32.to_le_bytes().to_vec();
    head.extend_from_slice(&(-1234.5f32).to_le_bytes());
    head.extend_from_slice(&678.25f32.to_le_bytes());
    head.extend_from_slice(&4u16.to_le_bytes());
    head.extend_from_slice(&[0x7F, 5]);
    (head, [8, 7, 6, 5, 4, 3, 2, 1])
}

/// `420 Reconnect` laid out by hand in the client's
/// order: `409`'s six (`dword`, `u16` map, `u8`, `u32`, `u8`, `u8`),
/// `405`'s five, the `wstr[20]` name, `405`'s `blob(8)`.
fn reconnect() -> Vec<u8> {
    let (head, time) = load_fields();
    let mut wire = super::STOC_RECONNECT.to_le_bytes().to_vec();
    wire.extend_from_slice(&1u32.to_le_bytes());
    wire.extend_from_slice(&0xD6u16.to_le_bytes());
    wire.push(9);
    wire.extend_from_slice(&0x0A0B_0C0Du32.to_le_bytes());
    wire.extend_from_slice(&[10, 11]);
    wire.extend_from_slice(&head);
    wire.extend_from_slice(&3u16.to_le_bytes());
    for unit in "Eve".encode_utf16() {
        wire.extend_from_slice(&unit.to_le_bytes());
    }
    wire.extend_from_slice(&time);
    wire
}

/// The same five fields and time as a `405`.
fn reconnect_as_load_map() -> Vec<u8> {
    let (head, time) = load_fields();
    let mut wire = STOC_LOAD_MAP.to_le_bytes().to_vec();
    wire.extend_from_slice(&head);
    wire.extend_from_slice(&time);
    wire
}

/// `read_reconnect` takes `420`'s fields 6–10 and 12 — `405`'s order, the
/// name (11) skipped — and so reads what `read_load_map` reads from the
/// same values sent as a `405`; the typed layer's `Reconnect` agrees.
#[test]
fn a_reconnect_carries_the_load_map_around_the_name() {
    use crate::game::decode::decode;
    use crate::game::typed::GameMessage;
    use eden_core::Cursor;

    let wire = reconnect();
    let mut cursor = Cursor::new(&wire);
    let message = decode(&mut cursor).expect("420 decodes");
    assert!(cursor.is_empty());
    let load = GameSession::read_reconnect(&message).expect("the 405 half");
    let load_map = reconnect_as_load_map();
    let expected =
        GameSession::read_load_map(&decode(&mut Cursor::new(&load_map)).expect("405 decodes"))
            .expect("405");
    assert_eq!(load, expected);
    assert_eq!(
        (load.map_file_id, load.plane, load.unknown0, load.unknown1),
        (156_827, 4, 0x7F, 5)
    );
    assert_eq!(load.trailer, [8, 7, 6, 5, 4, 3, 2, 1]);
    let GameMessage::Reconnect { load: typed, .. } =
        GameMessage::from_message(&message).expect("types")
    else {
        panic!("420 types as Reconnect");
    };
    assert_eq!(typed, load);
}

/// `420` in `InstanceHead` is the opening set, the spawn and the map load
/// in one: `MapLoaded` with the map recorded and **no send** — no `145`,
/// `136` or `144` — then `398` → `InWorld`.
#[test]
fn a_reconnect_loads_the_map_without_a_send() {
    let mut session = keyed();
    let unhandled = session.unhandled();
    let actions = session
        .handle(Event::Received(&reconnect()))
        .expect("reconnect");
    assert!(actions.is_empty(), "{actions:?}");
    assert_eq!(session.phase(), Phase::MapLoaded);
    let expected = GameSession::read_load_map(
        &crate::game::decode::decode(&mut eden_core::Cursor::new(&reconnect_as_load_map()))
            .expect("405 decodes"),
    )
    .expect("405");
    assert_eq!(session.map_load(), Some(expected));
    assert_eq!(session.unhandled(), unhandled, "acted on, not counted");

    let actions = session
        .handle(Event::Received(&enter_world()))
        .expect("enter world");
    assert!(actions.is_empty());
    assert_eq!(session.phase(), Phase::InWorld);
}

/// A `420` in any phase past `InstanceHead` changes nothing but the
/// unhandled counter: no send, the phase and the recorded map stay.
#[test]
fn a_reconnect_outside_the_instance_head_is_only_counted() {
    let mut item_stream = keyed();
    item_stream
        .handle(Event::Received(&opening_set()))
        .expect("open");
    let mut map_loaded = loading();
    map_loaded
        .handle(Event::Received(&load_map(214_476, 1.0, 2.0, 3)))
        .expect("load map");
    let mut in_world = loading();
    in_world
        .handle(Event::Received(&load_map(214_476, 1.0, 2.0, 3)))
        .expect("load map");
    in_world
        .handle(Event::Received(&enter_world()))
        .expect("enter world");
    let sessions = [item_stream, loading(), map_loaded, in_world];
    let phases = [
        Phase::ItemStream,
        Phase::SpawnRequested,
        Phase::MapLoaded,
        Phase::InWorld,
    ];
    for (mut session, phase) in sessions.into_iter().zip(phases) {
        assert_eq!(session.phase(), phase);
        let (unhandled, map) = (session.unhandled(), session.map_load());
        let actions = session
            .handle(Event::Received(&reconnect()))
            .expect("reconnect");
        assert!(actions.is_empty(), "{phase:?}: {actions:?}");
        assert_eq!(session.phase(), phase);
        assert_eq!(session.map_load(), map, "{phase:?}");
        assert_eq!(
            session.unhandled(),
            unhandled.saturating_add(1),
            "{phase:?}"
        );
    }
}

/// The session's and its configuration's `Debug` print neither the
/// persistent system GUID nor buffered plaintext, and a decoder's prints no
/// bytes. **Fails if** either type derives `Debug` again.
#[test]
fn debug_prints_neither_the_system_guid_nor_plaintext() {
    use crate::game::stream::StreamDecoder;
    // 0xC7 = 199, 0xC9 = 201: bytes no other field holds.
    let mut config = config();
    config.request_players_blob = [0xC7; 16];
    let config_text = format!("{config:?}");
    let session = GameSession::new(config).expect("a known build");
    let session_text = format!("{session:?}");
    let mut decoder = StreamDecoder::new();
    decoder.push(&[0xC9; 8]);
    let decoder_text = format!("{decoder:?}");
    for text in [&config_text, &session_text] {
        assert!(!text.contains("199, 199"), "{text}");
    }
    assert!(!decoder_text.contains("201, 201"), "{decoder_text}");
}
