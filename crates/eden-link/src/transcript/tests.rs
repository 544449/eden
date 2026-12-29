//! Tests for the log replay.
//!
//! # Every fixture here is synthetic, and the one exception is gated
//!
//! The log is real account traffic. `.gitignore` refuses `*.pkt.txt` and
//! the log reader refuses a copy inside the repository, so **no log byte
//! is in this file**. The records below are built from invented values, and
//! from [`RECV_TABLE`] rather than by hand wherever a size is involved, so a
//! fixture cannot drift from the row the decoder actually uses.
//!
//! [`the_reference_log_replays_both_instances`] is the one test that reads
//! a real log. It reads it **in place**, from `EDEN_GAME_PKT`, and asserts
//! only protocol integers — map file ids, spawn coordinates, opcodes and
//! record counts, all of which are already public.
//! `EDEN_GAME_PKT_REQUIRED` turns its skip into a failure.
//!
//! # What the fixtures vary
//!
//! The synthetic tests here **vary the thing under test** rather than restating
//! it:
//!
//! - the two-instance test gives the two legs **different answers**, so a
//!   handler that ignores its payload passes the first and fails the second;
//! - [`the_second_instance_needs_its_boundary_record`] checks the segmentation
//!   — remove the `CtoA` record and one instance disappears;
//! - [`a_short_tail_changes_only_the_tail`] varies the tail's *logged* value
//!   against a synthesised one and asserts everything before it is identical;
//! - [`wire_bytes_fed_as_a_struct_trip_the_zero_extension_check`] is the
//!   negative control on the framing premise;
//! - [`a_repeat_count_is_rewritten_only_when_groups_are_missing`] asserts the
//!   rewrite counter moves **and** that it stays still when nothing is
//!   missing, because a counter that only ever goes up cannot distinguish
//!   "the rewrite fired" from "the rewrite is unconditional".
//!
//! And the acceptance criterion is **both legs or neither**: an assertion that
//! holds on instance 1 alone is satisfied by a hard-coded constant.

use eden_network::game::build::{BUILD_38833, BUILD_38888, BUILD_38967, BUILD_38974};
use eden_network::game::descriptor::unpacked_size;
use eden_network::game::session::{
    STOC_CHAPTER_MASK, STOC_CHARACTER, STOC_CONFIG_END, STOC_ENTER_WORLD, STOC_LOAD_MAP,
    STOC_MAP_DATA, STOC_START_LOCATION,
};
use eden_network::game::{Descriptor, Field, FieldKind, RECV_TABLE, find_recv};

use super::*;

// --- Building a log -----------------------------------------------------

/// The numbering the synthetic logs below are written in: canonical, and
/// named explicitly because they carry no build line.
const FIXTURE_BUILD: u32 = BUILD_38833;

/// The build the reference log (`fmt=pkt-2`) is
/// replayed as. Its header predates the build line, so it is named here.
/// Assumed: canonical numbering — 38833 and 38888 share every table and the
/// builds between are assumed to (`eden_network::game::build`).
const REFERENCE_LOG_BUILD: u32 = BUILD_38833;

/// A header whose values are invented. No GUID from any log is here.
fn header() -> GameConnectHeader {
    GameConnectHeader {
        build_id: FIXTURE_BUILD,
        world_id: 3,
        map_id: 449,
        player_hash: 0x1234_5678,
        account_uuid: [0xA1; 16],
        character_uuid: [0xB2; 16],
        unknown0: 0,
        unknown1: 0,
    }
}

/// An all-zero unpacked struct of exactly the size the descriptor list
/// implies, with the opcode dword written.
///
/// **Sized from [`RECV_TABLE`], never by hand.** A hand-written length is a
/// second copy of a fact the table already holds, and the two would rot apart
/// silently — the fixture would still decode, at the wrong size.
///
/// Zero is a legitimate struct: every `Int` slot's high bytes are zero (which
/// is what the framing check wants), every array count is zero and every
/// string is its own terminator.
fn zeroed(opcode: u16) -> Vec<u8> {
    zeroed_as(ProtocolBuild::B38833, opcode).1
}

/// [`zeroed`] as a given build's client records it: sized from that build's
/// row for the **canonical** opcode, and carrying its **wire** opcode, which
/// is returned beside the bytes.
fn zeroed_as(build: ProtocolBuild, canonical: u16) -> (u16, Vec<u8>) {
    let format = build.format(canonical).expect("registered in this build");
    let wire = build.wire(canonical).expect("registered in this build");
    let size = usize::try_from(unpacked_size(format.fields()).expect("a well-formed list"))
        .expect("a small struct");
    let mut out = vec![0u8; size];
    poke_u32(&mut out, 0, u32::from(wire));
    (wire, out)
}

/// Writes a little-endian `u32` at `offset`.
fn poke_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset.saturating_add(4)].copy_from_slice(&value.to_le_bytes());
}

/// One log record, in the log's `P`/`H` grammar.
///
/// The `name`, `len_src` and `pack` columns are filled with values this
/// module never reads, precisely to prove it never reads them: the parser
/// takes the direction and the opcode off the `P` line and the bytes off the
/// `H` lines, and **`F` lines are never emitted at all**.
fn record(seq: u32, direction: &str, opcode: u16, unpacked: &[u8]) -> String {
    use std::fmt::Write as _;

    let mut out = format!(
        "P {seq} {direction} 0 0 {opcode} {opcode:#06x} Fixture {} table 0\n",
        unpacked.len()
    );
    for (index, chunk) in unpacked.chunks(16).enumerate() {
        let offset = index.saturating_mul(16);
        let _ = write!(out, "H {offset:08X} ");
        for byte in chunk {
            let _ = write!(out, "{byte:02x} ");
        }
        out.push_str("|................|\n");
    }
    out.push('\n');
    out
}

/// A `405 LoadMap` struct with the four values a caller can check.
///
/// Offsets in the struct: `+0x04` the archive map file id, `+0x08`/`+0x0c` the spawn
/// as two `f32`s, `+0x10` the plane, `+0x14` the facing, `+0x18` a fifth
/// value, `+0x1c` the 64-bit server time.
fn load_map(map_file_id: u32, x: f32, y: f32, trailer: u8) -> Vec<u8> {
    load_map_as(ProtocolBuild::B38833, map_file_id, x, y, trailer).1
}

/// [`load_map`] in a given build's numbering, with its wire opcode.
fn load_map_as(
    build: ProtocolBuild,
    map_file_id: u32,
    x: f32,
    y: f32,
    trailer: u8,
) -> (u16, Vec<u8>) {
    let (wire, mut out) = zeroed_as(build, STOC_LOAD_MAP);
    poke_u32(&mut out, 0x04, map_file_id);
    poke_u32(&mut out, 0x08, x.to_bits());
    poke_u32(&mut out, 0x0c, y.to_bits());
    out[0x1c..0x24].fill(trailer);
    (wire, out)
}

/// One instance's `StoC` sequence, in the order `GameSession` requires: the
/// opening set, then the item stream, then the spawn, then the world.
fn instance(seq: u32, map_file_id: u32, x: f32, y: f32, agents: u32) -> String {
    instance_as(ProtocolBuild::B38833, seq, map_file_id, x, y, agents)
}

/// [`instance`] as a given build's client records it: wire opcodes and that
/// build's row sizes.
fn instance_as(
    build: ProtocolBuild,
    seq: u32,
    map_file_id: u32,
    x: f32,
    y: f32,
    agents: u32,
) -> String {
    let mut out = String::new();
    let mut next = seq;
    let mut push = |(opcode, bytes): (u16, Vec<u8>)| {
        out.push_str(&record(next, DIRECTION_STOC, opcode, &bytes));
        next = next.saturating_add(1);
    };
    for canonical in [
        STOC_CHAPTER_MASK,
        STOC_CONFIG_END,
        STOC_CHARACTER,
        STOC_MAP_DATA,
        eden_network::game::StocOpcode::ManifestPhase.code(),
        STOC_START_LOCATION,
    ] {
        push(zeroed_as(build, canonical));
    }
    push(load_map_as(build, map_file_id, x, y, 0xAA));
    for _ in 0..agents {
        push(zeroed_as(build, OPCODE_AGENT_CREATE));
    }
    push(zeroed_as(build, STOC_ENTER_WORLD));
    out
}

/// A `CtoA` instance request — the replay's
/// instance boundary.
fn instance_request(seq: u32, opcode: u16) -> String {
    record(seq, DIRECTION_CTOA, opcode, &[0u8; 8])
}

/// **Two instances, two different answers.** This is the whole shape of the
/// acceptance test: a fixture that bakes the first answer fails the second.
///
/// The numbers are invented and deliberately unlike the log's, so that a
/// reader cannot mistake this fixture for a real log's values — those live
/// in [`the_reference_log_replays_both_instances`] and is gated.
fn two_instances() -> String {
    let mut out = String::new();
    out.push_str(&instance_request(1, ctoa::REQUEST_GAME_INSTANCE));
    out.push_str(&instance(10, 111_111, 100.0, 200.0, 3));
    out.push_str(&instance_request(100, ctoa::REQUEST_GUILD_HALL));
    out.push_str(&instance(110, 222_222, -300.0, 400.0, 5));
    out
}

fn replayed(log: &str) -> Replay {
    replay_log_as(log, FIXTURE_BUILD).expect("the log replays")
}

// --- The path ---------------------------------------------------------------

/// The whole path: log text → unpacked structs → wire → cipher →
/// `GameLink` → `GameSession` → two `MapLoad`s.
///
/// **Both legs or neither.** Every assertion below is made twice, on values
/// that differ, so a hard-coded map id, a stale constant or a handler that
/// ignores its payload passes the first and fails the second.
#[test]
fn the_whole_path_runs_log_text_to_two_different_map_loads() {
    let out = replayed(&two_instances());

    assert_eq!(out.instances.len(), 2, "two instance loads, not one");
    let first = out.instances[0];
    let second = out.instances[1];

    assert_eq!(first.map_load.map_file_id, 111_111);
    assert_eq!(second.map_load.map_file_id, 222_222);
    assert_ne!(
        first.map_load.map_file_id, second.map_load.map_file_id,
        "the two legs must not be able to share an answer"
    );

    assert!((f32::from_bits(first.map_load.spawn_x_bits) - 100.0).abs() < f32::EPSILON);
    assert!((f32::from_bits(first.map_load.spawn_y_bits) - 200.0).abs() < f32::EPSILON);
    assert!((f32::from_bits(second.map_load.spawn_x_bits) + 300.0).abs() < f32::EPSILON);
    assert!((f32::from_bits(second.map_load.spawn_y_bits) - 400.0).abs() < f32::EPSILON);

    assert_eq!(first.agent_spawns, 3);
    assert_eq!(second.agent_spawns, 5);
    assert_eq!(first.phase, Phase::InWorld);
    assert_eq!(second.phase, Phase::InWorld);
    assert_eq!(out.phase, Phase::InWorld);
}

/// The comparison run without the instance boundary: without the `CtoA` record between
/// them, the second leg's messages arrive at a session that has already
/// loaded, and `GameSession` ignores every one of them.
///
/// **This is what makes the two-instance test a test.** If the boundary did
/// nothing, the first test would still pass on leg 1 and the second
/// `MapLoad` would silently never appear.
#[test]
fn the_second_instance_needs_its_boundary_record() {
    let mut log = String::new();
    log.push_str(&instance_request(1, ctoa::REQUEST_GAME_INSTANCE));
    log.push_str(&instance(10, 111_111, 100.0, 200.0, 3));
    // The `CtoA 37` that opened the second instance is REMOVED.
    log.push_str(&instance(110, 222_222, -300.0, 400.0, 5));

    let out = replayed(&log);
    assert_eq!(
        out.instances.len(),
        1,
        "with no boundary the second leg's 409 arrives outside InstanceHead \
         and the session has nothing to advance"
    );
    assert_eq!(out.instances[0].map_load.map_file_id, 111_111);
}

/// The request that opens the **first** instance must not reset a session that
/// is still handshaking.
///
/// `reset_instance` moves the phase to `InstanceHead`, so firing it during
/// `Keying` would skip the key frame. The guard is *"only once a map has
/// loaded"*, and this pins it.
#[test]
fn the_first_instance_request_does_not_reset_a_handshaking_session() {
    let mut log = String::new();
    // Three requests before anything has loaded.
    log.push_str(&instance_request(1, ctoa::REQUEST_GAME_INSTANCE));
    log.push_str(&instance_request(2, ctoa::REQUEST_GUILD_HALL));
    log.push_str(&instance_request(3, ctoa::REQUEST_GAME_INSTANCE));
    log.push_str(&instance(10, 111_111, 100.0, 200.0, 0));

    let out = replayed(&log);
    assert_eq!(out.instances.len(), 1);
    assert_eq!(out.instances[0].map_load.map_file_id, 111_111);
}

/// **The connect header cannot reach any value a replay produces.**
///
/// Catches the header becoming load-bearing. `GameSession` reads
/// `config.header` at one site — `on_connected`, where `header.to_bytes()`
/// becomes an `Action::SendClear` — and the double discards both cleartext
/// frames. If a future change made any field reachable, this goes red.
///
/// **Two headers that differ in every field, and the whole `Replay` compared,
/// not a chosen list of its parts.** Picking fields to compare would be
/// asserting that the ones I thought of are unaffected, which is the weaker
/// claim and the one that rots: a field added to `Replay` later would be
/// outside a hand-written list and inside this equality.
///
/// The second header carries a non-zero `map_id`, because that is the field a
/// reader is most likely to believe matters — `GameSessionConfig`'s docs call
/// `map_id` *"the one `AtoC 9 GameServerInfo` carried"*. It does not matter
/// here.
///
/// It would legitimately go red the day the session reads the header somewhere
/// the double does not discard, which is a real change and is exactly what this
/// exists to surface.
#[test]
fn the_connect_header_is_inert_in_a_replay() {
    let log = two_instances();

    // Every field differs; `build_id` only within the canonical numbering
    // (38888 = 38833's, `eden_network::game::build`), because the build id selects the
    // numbering and is NOT inert.
    let other = GameConnectHeader {
        build_id: BUILD_38888,
        world_id: 99,
        map_id: 4,
        player_hash: 0xDEAD_BEEF,
        account_uuid: [0x5A; 16],
        character_uuid: [0xA5; 16],
        unknown0: 7,
        unknown1: 11,
    };
    assert_ne!(
        header(),
        other,
        "the two headers must differ, or this test compares one thing with itself"
    );

    let a = replay_with_header(&log, header()).expect("replays");
    let b = replay_with_header(&log, other).expect("replays");

    assert_eq!(
        a, b,
        "the connect header reached a value in the replay's output"
    );
    // And the run was not vacuous: it did reach both instances.
    assert_eq!(a.instances.len(), 2);

    // The public entry points' header (the log's build, zeros elsewhere)
    // agrees too; an unknown build is refused, not replayed.
    assert_eq!(replay_log_as(&log, FIXTURE_BUILD).expect("replays"), a);
    let stated = format!("{}{log}", build_line(FIXTURE_BUILD));
    assert_eq!(replay_log(&stated).expect("replays"), a);
    let unknown = GameConnectHeader {
        build_id: 12_345,
        ..other
    };
    assert!(replay_with_header(&log, unknown).is_err());
}

/// `reached_world` is the half of `phase` a boundary-limited caller can act on.
///
/// Catches it being wired to the wrong phase, or to a constant. `eden-cli` has
/// only an `eden-link` edge, so it can hold a `Phase` by inference but cannot
/// name one — it cannot write `phase == Phase::InWorld` itself. If this
/// predicate were wrong, nothing on that side of the boundary could tell.
///
/// **Both answers are asserted, on runs that differ.** A predicate checked only
/// where it is true is satisfied by `true`.
#[test]
fn reached_world_answers_both_ways_and_agrees_with_the_phase() {
    // Two complete instances: both reach the world, and so does the link.
    let out = replayed(&two_instances());
    assert!(out.reached_world());
    assert_eq!(out.reached_world(), out.phase == Phase::InWorld);
    for instance in &out.instances {
        assert!(instance.reached_world());
        assert_eq!(instance.reached_world(), instance.phase == Phase::InWorld);
    }

    // One `405` with no `409`/`427` before it: the session decodes it, never
    // acts on it, and no instance is produced -- so the link is still in the
    // opening set and the predicate must say so.
    let stalled = replayed(&record(
        1,
        DIRECTION_STOC,
        STOC_LOAD_MAP,
        &load_map(111_111, 100.0, 200.0, 0xEE),
    ));
    assert_eq!(stalled.instances, []);
    assert!(
        !stalled.reached_world(),
        "the predicate must be able to say no, or it tests nothing"
    );
    assert_eq!(stalled.reached_world(), stalled.phase == Phase::InWorld);
}

// --- The log's build ----------------------------------------------------

/// The packet logger's build header line. Pinned as text: it is the producer's
/// format, not a value of this module's.
fn build_line(build_id: u32) -> String {
    format!("# GW client version {build_id}\n")
}

/// **A 38974 log replays under 38974's numbering.** Its opening set and
/// `405 LoadMap` sit one wire number higher than 38833's, and `MapData`
/// carries a seventh field.
///
/// Catches the replay decoding a log with one fixed numbering: under
/// 38833's, wire 406 is `ManifestChunk`, not `LoadMap`, and the run below is
/// required to differ.
#[test]
fn a_38974_log_replays_under_its_own_numbering() {
    let build = ProtocolBuild::from_build_id(BUILD_38974).expect("a known build");
    assert_ne!(
        build.wire(STOC_LOAD_MAP),
        Some(STOC_LOAD_MAP),
        "the premise: LoadMap moved in this build"
    );
    let mut body = String::new();
    body.push_str(&instance_request(1, ctoa::REQUEST_GAME_INSTANCE));
    body.push_str(&instance_as(build, 10, 333_333, 50.0, -60.0, 2));
    body.push_str(&instance_request(100, ctoa::REQUEST_GUILD_HALL));
    body.push_str(&instance_as(build, 110, 444_444, -70.0, 80.0, 4));
    let log = format!("{}{body}", build_line(BUILD_38974));

    let out = replay_log(&log).expect("a 38974 log replays");
    let loads: Vec<(u32, u64)> = out
        .instances
        .iter()
        .map(|leg| (leg.map_load.map_file_id, leg.agent_spawns))
        .collect();
    assert_eq!(loads, vec![(333_333, 2), (444_444, 4)]);
    assert!(out.instances.iter().all(Instance::reached_world));
    assert!(
        out.counters.dropped.is_empty(),
        "{:?}",
        out.counters.dropped
    );
    assert_eq!(out.counters.link.decoded, out.counters.injected);

    // 38967 shares the numbering; named by the caller, it replays the same.
    assert_eq!(replay_log_as(&body, BUILD_38967).expect("replays"), out);
    // The silent failure this closes: the same records under 38833's
    // numbering do not produce these loads.
    let canonical = replay_log_as(&body, FIXTURE_BUILD)
        .ok()
        .map(|replay| replay.instances);
    assert_ne!(canonical, Some(out.instances));
}

/// **A log's build is never guessed.** No build line, an unknown one,
/// two different ones, a caller disagreeing with the header, or a line that
/// is not a number: each is refused before anything is replayed. An agreeing
/// repeat is not a conflict.
///
/// Catches a default creeping back in.
#[test]
fn a_log_build_that_is_missing_unknown_or_ambiguous_is_refused() {
    /// A client build with no known numbering.
    const UNKNOWN_BUILD: u32 = 38_881;
    let body = two_instances();

    assert!(matches!(
        replay_log(&body),
        Err(TranscriptError::BuildNotStated)
    ));
    let unknown = format!("{}{body}", build_line(UNKNOWN_BUILD));
    assert!(matches!(
        replay_log(&unknown),
        Err(TranscriptError::UnknownBuild(UnknownBuild(UNKNOWN_BUILD)))
    ));
    assert!(matches!(
        replay_log_as(&body, UNKNOWN_BUILD),
        Err(TranscriptError::UnknownBuild(UnknownBuild(UNKNOWN_BUILD)))
    ));
    let restarted = format!(
        "{}{body}{}",
        build_line(BUILD_38967),
        build_line(BUILD_38974)
    );
    assert!(matches!(
        replay_log(&restarted),
        Err(TranscriptError::BuildConflict {
            stated: BUILD_38967,
            other: BUILD_38974
        })
    ));
    let stated = format!("{}{body}", build_line(BUILD_38974));
    assert!(matches!(
        replay_log_as(&stated, FIXTURE_BUILD),
        Err(TranscriptError::BuildConflict {
            stated: BUILD_38974,
            other: FIXTURE_BUILD
        })
    ));
    let malformed = format!(
        "{}{body}",
        build_line(BUILD_38974).replace(&BUILD_38974.to_string(), "x")
    );
    assert!(matches!(
        replay_log(&malformed),
        Err(TranscriptError::BuildLineMalformed)
    ));

    let repeated = format!(
        "{}{}{body}",
        build_line(FIXTURE_BUILD),
        build_line(FIXTURE_BUILD)
    );
    let expected = replayed(&body);
    assert_eq!(replay_log(&repeated).expect("replays"), expected);
    assert_eq!(
        replay_log_as(&repeated, FIXTURE_BUILD).expect("replays"),
        expected
    );
}

// --- The filter -------------------------------------------------------------

/// An undecodable opcode is dropped, counted **by opcode**, and does not reach
/// the keystream.
///
/// **Every registered opcode decodes**, so the only records the filter can
/// meet are **unregistered** opcodes — `330` here, one of the five numbers no
/// block registers. `353 ReportDetailAll` is injected, and the test pins that
/// too.
#[test]
fn an_undecodable_opcode_is_dropped_and_counted_by_opcode() {
    const UNREGISTERED: u16 = 330;
    const DECODABLE: u16 = 353;
    assert!(find_recv(UNREGISTERED).is_none(), "the fixture's premise");
    assert!(
        find_recv(DECODABLE).expect("registered").is_decodable(),
        "353 decodes"
    );

    let mut log = String::new();
    log.push_str(&instance_request(1, ctoa::REQUEST_GAME_INSTANCE));
    log.push_str(&instance(10, 111_111, 100.0, 200.0, 0));
    // Two of them, between the load and the world, and one 353.
    log.push_str(&record(90, DIRECTION_STOC, UNREGISTERED, &[0u8; 8]));
    log.push_str(&record(91, DIRECTION_STOC, UNREGISTERED, &[0u8; 8]));
    log.push_str(&record(92, DIRECTION_STOC, DECODABLE, &zeroed(DECODABLE)));

    let out = replayed(&log);
    assert_eq!(out.instances.len(), 1, "the replay is not derailed");
    assert_eq!(
        out.counters.dropped,
        vec![(UNREGISTERED, 2)],
        "dropped by opcode, so a silent drop is distinguishable from a decode"
    );
    assert_eq!(
        out.counters.records,
        out.counters.injected + 2,
        "every record is either injected or counted as dropped"
    );
}

/// The property that makes the filter safe rather than lucky, and it **expires
/// silently** without a test.
///
/// `GameSession` sequences on eleven opcodes;
/// if one of them ever had an unknown field list, the filter would drop a
/// record the phase machine acts on and the replay would stall with no
/// diagnostic. The day a lifecycle opcode with unknown fields is added, this
/// goes red — which is the whole point of it being a test and not a comment.
#[test]
fn every_opcode_the_session_acts_on_is_decodable() {
    let acted_on = [
        STOC_CHAPTER_MASK,
        STOC_CONFIG_END,
        STOC_CHARACTER,
        STOC_MAP_DATA,
        STOC_START_LOCATION,
        STOC_LOAD_MAP,
        eden_network::game::session::STOC_RECONNECT,
        STOC_ENTER_WORLD,
        eden_network::game::session::STOC_DISCONNECT,
        eden_network::game::session::STOC_REDIRECT,
        eden_network::game::session::STOC_PING_REQUEST,
    ];
    assert_eq!(
        acted_on.len(),
        eden_network::game::session::sequencing_opcodes().len(),
        "every opcode session.rs sequences on"
    );
    for opcode in acted_on {
        let format = find_recv(opcode).expect("registered");
        assert!(
            format.is_decodable(),
            "opcode {opcode} ({}) is sequenced on but has no field list, so the \
             filter would drop it",
            format.name()
        );
    }
}

// --- The framing premise ----------------------------------------------------

/// The negative control on the zero-extension check: bytes in the **wire**
/// framing, fed where an unpacked struct belongs, are refused.
///
/// This is the check that sits outside the `decode ∘ encode` circularity —
/// it tests what framing the input is in, which a round trip cannot.
///
/// **It is a detector, not a decision procedure, and saying so is the point.**
/// It fires when a shifted read lands non-zero bytes in an `Int` slot's high
/// half. An all-zero wire record would pass it, because an all-zero record is
/// a legal struct too. The fixture therefore carries non-zero data in the
/// position the shift moves into the high half — which is what a real record
/// carries and what `405`'s trailing blob holds.
#[test]
fn wire_bytes_fed_as_a_struct_trip_the_zero_extension_check() {
    // `405` on the wire: u16 opcode, u32 file id, 2 x f32, u16 plane, u8, u8,
    // blob(8) -- 26 bytes. Read as a struct, every field lands two bytes
    // early, and the `Int(2)` slot at struct offset 0x10 takes wire bytes
    // 16..20, i.e. the two `u8`s and the first two blob bytes.
    let mut wire = Vec::new();
    wire.extend_from_slice(&STOC_LOAD_MAP.to_le_bytes());
    wire.extend_from_slice(&111_111u32.to_le_bytes());
    wire.extend_from_slice(&100.0f32.to_bits().to_le_bytes());
    wire.extend_from_slice(&200.0f32.to_bits().to_le_bytes());
    wire.extend_from_slice(&0u16.to_le_bytes());
    wire.push(0x7F);
    wire.push(0x01);
    wire.extend_from_slice(&[0xEE; 8]);
    assert_eq!(wire.len(), 26, "the wire form, not the 36-byte struct");

    let log = record(1, DIRECTION_STOC, STOC_LOAD_MAP, &wire);
    let err = replay_log_as(&log, FIXTURE_BUILD).expect_err("the framing is wrong");
    assert!(
        matches!(
            err,
            TranscriptError::IntHighBytesSet {
                opcode: STOC_LOAD_MAP,
                ..
            }
        ),
        "expected the framing check to fire, got {err:?}"
    );
}

/// And the same bytes in the **right** framing are accepted, so the test above
/// is testing the framing rather than the message.
#[test]
fn the_same_message_in_the_right_framing_is_accepted() {
    let log = record(
        1,
        DIRECTION_STOC,
        STOC_LOAD_MAP,
        &load_map(111_111, 100.0, 200.0, 0xEE),
    );
    let out = replayed(&log);
    // The session is in `InstanceHead` and not `SpawnRequested`, so it does not
    // ACT on the message -- but it decoded it, which is what this asserts.
    assert_eq!(out.counters.injected, 1);
    assert!(out.instances.is_empty(), "no 409/427 preceded it");
}

// --- The short tail ---------------------------------------------------------

/// A short tail is synthesised **loud** and counted, the sentinel reaches the
/// decoded message, and varying the tail changes the tail and nothing else.
///
/// `MapLoad::trailer` comes back as [`SENTINEL`] bytes, so anything downstream
/// that reads a field the log never carried is reading something obviously
/// invented rather than a plausible zero. Two runs — one where the log carried the blob and one where it did not —
/// must agree on every value the log *did* carry and disagree only on the
/// invented one.
#[test]
fn a_short_tail_is_loud_and_changes_only_the_tail() {
    let full = load_map(111_111, 100.0, 200.0, 0xAA);
    let mut short = full.clone();
    short.truncate(28);

    let leg = |body: &[u8]| {
        let mut log = String::new();
        log.push_str(&instance_request(1, ctoa::REQUEST_GAME_INSTANCE));
        log.push_str(&record(
            10,
            DIRECTION_STOC,
            STOC_MAP_DATA,
            &zeroed(STOC_MAP_DATA),
        ));
        log.push_str(&record(
            11,
            DIRECTION_STOC,
            STOC_START_LOCATION,
            &zeroed(STOC_START_LOCATION),
        ));
        log.push_str(&record(12, DIRECTION_STOC, STOC_LOAD_MAP, body));
        replayed(&log)
    };

    let carried = leg(&full).instances[0].map_load;
    let out = leg(&short);
    assert_eq!(out.instances.len(), 1);
    assert_eq!(out.counters.synthesised_fields, 1);
    assert_eq!(out.counters.synthesised_bytes, 8);
    let synthesised = out.instances[0].map_load;

    assert_eq!(carried.map_file_id, synthesised.map_file_id);
    assert_eq!(carried.spawn_x_bits, synthesised.spawn_x_bits);
    assert_eq!(carried.spawn_y_bits, synthesised.spawn_y_bits);
    assert_eq!(carried.plane, synthesised.plane);
    assert_eq!(carried.unknown0, synthesised.unknown0);
    assert_eq!(carried.unknown1, synthesised.unknown1);
    assert_eq!(carried.trailer, [0xAA; 8], "the logged tail");
    assert_eq!(synthesised.trailer, [SENTINEL; 8], "the invented one");
    assert_ne!(
        carried.trailer, synthesised.trailer,
        "if these agreed the comparison would be testing nothing"
    );
}

// --- The repeat group -------------------------------------------------------

/// `415 PrefetchBatch` declares 16 entries and a record holds 12. The count is
/// rewritten to the groups present, counted, and the replay does not stall.
///
/// **Both directions are asserted.** A rewrite counter that only ever goes up
/// cannot distinguish *"the rewrite fired"* from *"the rewrite is
/// unconditional"*, so the second half of this test hands it a record whose
/// declared count already matches and requires the counter to stay at zero.
#[test]
fn a_repeat_count_is_rewritten_only_when_groups_are_missing() {
    const PREFETCH: u16 = 415;
    let format = find_recv(PREFETCH).expect("registered");
    assert_eq!(
        Descriptor::new(*format.fields().first().expect("a first descriptor")).kind(),
        Some(FieldKind::Repeat),
        "the fixture's premise: 0x100c is a Repeat and not a fixed u32[16]"
    );

    // struct: u32 opcode, u32 count, then `count` x {u32 id, u32 hash}.
    let batch = |declared: u32, groups: usize| {
        let mut out = vec![0u8; 8usize.saturating_add(groups.saturating_mul(8))];
        poke_u32(&mut out, 0, u32::from(PREFETCH));
        poke_u32(&mut out, 4, declared);
        for group in 0..groups {
            let at = 8usize.saturating_add(group.saturating_mul(8));
            let index = u32::try_from(group).expect("a small group index");
            poke_u32(&mut out, at, 449u32.saturating_add(index));
            poke_u32(
                &mut out,
                at.saturating_add(4),
                0x1000u32.saturating_add(index),
            );
        }
        out
    };

    // Declared 16, twelve present, at 104 bytes.
    let short = batch(16, 12);
    assert_eq!(short.len(), 104, "4 + 4 + 12 x 8");
    let out = replayed(&record(1, DIRECTION_STOC, PREFETCH, &short));
    assert_eq!(out.counters.repeat_rewrites, 1);
    assert_eq!(
        out.counters.injected, 1,
        "rewritten, not stalled or dropped"
    );

    // Declared 12, twelve present -- nothing to rewrite.
    let exact = batch(12, 12);
    let out = replayed(&record(1, DIRECTION_STOC, PREFETCH, &exact));
    assert_eq!(
        out.counters.repeat_rewrites, 0,
        "the counter must be able to stay still, or it tests nothing"
    );
    assert_eq!(out.counters.injected, 1);
}

// --- The array path ---------------------------------------------------------

/// An array whose payload is short is clamped to the elements present, and
/// counted.
///
/// It is the one place the fill is `Fill::Empty` rather than loud: a `0xDD`
/// count would declare 3.7 billion elements.
#[test]
fn a_short_array_is_clamped_to_the_elements_present_and_counted() {
    const CHUNK: u16 = 406; // `{arr8(1024)}`.
    let mut short = zeroed(CHUNK);
    poke_u32(&mut short, 4, 1024); // Declares the whole reserve...
    short.truncate(8 + 100); // ...and carries a hundred bytes of it.

    let out = replayed(&record(1, DIRECTION_STOC, CHUNK, &short));
    assert_eq!(out.counters.array_clamps, 1);
    assert_eq!(out.counters.injected, 1);
}

/// A record with no array count slot at all synthesises an empty array rather
/// than reading a length out of nothing.
#[test]
fn an_array_with_no_count_slot_is_synthesised_empty() {
    const CHUNK: u16 = 406;
    let mut stump = zeroed(CHUNK);
    stump.truncate(4); // The opcode dword and nothing else.

    let out = replayed(&record(1, DIRECTION_STOC, CHUNK, &stump));
    assert_eq!(out.counters.injected, 1);
    assert_eq!(out.counters.synthesised_fields, 1);
    assert_eq!(
        out.counters.synthesised_bytes,
        4 + 1024,
        "the widened count and the whole reserve"
    );
}

// --- The log grammar ----------------------------------------------------

/// A log with no `P` line replays nothing and is not an error. The minimum
/// valid input.
#[test]
fn an_empty_log_replays_nothing() {
    let out = replayed("");
    assert_eq!(out.instances, []);
    assert_eq!(out.counters.records, 0);
    assert_eq!(out.counters.injected, 0);
    assert_eq!(out.counters.dropped, []);
}

/// A torn line is skipped rather than failed on: a log's
/// tail may be cut mid-record.
#[test]
fn a_torn_log_is_skipped_rather_than_failed() {
    let mut log = String::new();
    log.push_str("P\n");
    log.push_str("P 1 StoC 0 0\n");
    log.push_str("P 2 StoC 0 0 notanopcode 0x0 X 0 table 0\n");
    log.push_str("H 00000000  zz zz |..|\n");
    log.push_str("F some.field 0x0 U32 = 7\n");
    log.push_str(&instance_request(3, ctoa::REQUEST_GAME_INSTANCE));
    log.push_str(&instance(10, 111_111, 100.0, 200.0, 0));
    log.push_str("P 900 StoC 0 0 405 0x195 Fixture 36 table 0\n");
    log.push_str("H 00000000  \n"); // A `P` with a payload-free `H`.

    let out = replayed(&log);
    assert_eq!(out.instances.len(), 1);
    assert_eq!(out.instances[0].map_load.map_file_id, 111_111);
}

/// `F` lines are the logger's interpretation and are never parsed. An `F` line carrying an
/// opcode-shaped token must not become a record.
#[test]
fn f_lines_are_never_read_as_records() {
    let mut log = record(
        1,
        DIRECTION_STOC,
        STOC_ENTER_WORLD,
        &zeroed(STOC_ENTER_WORLD),
    );
    log.push_str("F 2 StoC 0 0 405 0x195 Fake 36 table 0\n");
    let out = replayed(&log);
    assert_eq!(out.counters.records, 1, "the F line is not a record");
}

// --- What may be printed ----------------------------------------------------

/// Nothing in this module's `Debug` output can carry a payload.
///
/// The `Recorder` holds **enciphered writes** and the counters hold opcodes
/// and byte counts. A derived `Debug` on `RecorderState` would print the
/// former; `crate::game`'s `State` carries the same hand-written `Debug` for
/// the same reason, and its own test found the leak the moment a buffer
/// stopped being emptied.
#[test]
fn no_debug_prints_a_payload() {
    let recorder = Recorder::default();
    // Bytes whose decimal and hex renderings share no substring with the type
    // names around them, so a hit is a payload and never a false positive.
    recorder
        .send(REPLAY_CONNECTION, &[0x9A, 0x7C])
        .expect("the double accepts writes");

    // Pinned exactly rather than searched: a field added to `RecorderState`
    // shows up here as a diff instead of slipping past a substring check.
    assert_eq!(
        format!("{:?}", recorder.lock()),
        "RecorderState { writes: 1, .. }"
    );

    let rendered = format!("{recorder:?}");
    assert!(rendered.contains("writes: 1"), "{rendered}");
    for forbidden in ["154", "124", "9a", "9A", "7c", "7C"] {
        assert!(
            !rendered.contains(forbidden),
            "the payload byte {forbidden} reached a Debug: {rendered}"
        );
    }
}

// --- The reference log, gated -------------------------------------------

/// The environment variable naming a real `pkt-2` log.
///
/// **Not a path literal.** The log lives at a
/// different absolute path on every machine, and a search run at the wrong
/// prefix returns nothing — which is exactly what a passing skip looks like.
const LOG_ENV: &str = "EDEN_GAME_PKT";

/// Turns this test's skip into a failure.
const LOG_REQUIRED_ENV: &str = "EDEN_GAME_PKT_REQUIRED";

/// **The acceptance test.** The reference log's two instance loads, which
/// give different answers.
///
/// Expected values:
///
/// | | entering | returning |
/// |---|---|---|
/// | map **file** id (`405 +0x04`) | 214476 | 127484 |
/// | spawn | (−8329.79, 14504.88) | (3505.00, 7245.00) |
/// | `32 Create` records | 80 | 51 |
///
/// **A fixture that bakes the first instance's answer fails the second**, and
/// that is the property that makes this a test rather than a restatement. The
/// two are from different campaigns and both file ids are map containers in the
/// retail archive.
///
/// It covers *"a map loads and yields a file id and a spawn point"* and nothing
/// about any failure path.
#[test]
fn the_reference_log_replays_both_instances() {
    let Some(path) = std::env::var_os(LOG_ENV) else {
        assert!(
            std::env::var_os(LOG_REQUIRED_ENV).is_none(),
            "{LOG_REQUIRED_ENV} is set and {LOG_ENV} is not: refusing to \
             report a skip as a pass"
        );
        println!("skipping: {LOG_ENV} is not set");
        return;
    };
    let log = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => {
            assert!(
                std::env::var_os(LOG_REQUIRED_ENV).is_none(),
                "{LOG_REQUIRED_ENV} is set and the log did not open: {error}"
            );
            println!("skipping: the log named by {LOG_ENV} did not open");
            return;
        }
    };

    let out = replay_log_as(&log, REFERENCE_LOG_BUILD).expect("the log replays");

    assert_eq!(out.instances.len(), 2, "the log holds two instance loads");
    let entering = out.instances[0];
    let returning = out.instances[1];

    assert_eq!(entering.map_load.map_file_id, 214_476, "Kamadan");
    assert_eq!(returning.map_load.map_file_id, 127_484, "Warriors Isle");

    let spawn = |load: MapLoad| {
        (
            f32::from_bits(load.spawn_x_bits),
            f32::from_bits(load.spawn_y_bits),
        )
    };
    let (x1, y1) = spawn(entering.map_load);
    let (x2, y2) = spawn(returning.map_load);
    assert!((x1 + 8329.79).abs() < 0.01, "entering spawn x is {x1}");
    assert!((y1 - 14504.88).abs() < 0.01, "entering spawn y is {y1}");
    assert!((x2 - 3505.00).abs() < 0.01, "returning spawn x is {x2}");
    assert!((y2 - 7245.00).abs() < 0.01, "returning spawn y is {y2}");

    assert_eq!(entering.agent_spawns, 80);
    assert_eq!(returning.agent_spawns, 51);

    assert_eq!(entering.phase, Phase::InWorld);
    assert_eq!(returning.phase, Phase::InWorld);

    // The subset, stated as numbers rather than left implicit.
    assert_eq!(out.counters.records, 5117);
    assert_eq!(out.counters.injected, 3074);
    let dropped: u64 = out.counters.dropped.iter().map(|(_, n)| n).sum();
    assert_eq!(dropped, 2043);
    assert_eq!(out.counters.dropped.len(), 92, "92 undecodable opcodes");

    // **STREAM INTEGRITY.** Every injected record must decode as exactly one
    // message. A repack that mis-scales an array count or copies a repeat count
    // declares more bytes than it emitted, so the `StreamDecoder` waits for
    // them and then eats the FOLLOWING record's bytes -- the stream
    // desynchronises and `decoded` falls below `injected`.
    //
    // Copying `415`'s declared count leaves every assertion above green,
    // because all eleven `415` records come after both `405` and `398` -- so a
    // desync they cause cannot reach either map load.
    //
    // **This is not the `unhandled` metric the module docs disqualify.** That
    // one is a quality score the filter can game -- dropping more records
    // improves it. This is an identity between two counts on opposite sides of
    // the cipher, and dropping a record lowers both sides equally, so it
    // cannot be improved by dropping anything.
    assert_eq!(
        out.counters.link.decoded, out.counters.injected,
        "every injected record must decode as exactly one message: a desynchronised stream shows up here and nowhere else"
    );
    assert_eq!(out.counters.link.decoded, 3074);

    // The `415` rewrite: eleven records, each declaring 16 and carrying 12.
    assert_eq!(out.counters.repeat_rewrites, 11);
    // No array falls short in this log.
    assert_eq!(out.counters.array_clamps, 0);

    // **The synthesis counters.**
    // Three rows have a client struct larger than what the log's logger
    // wrote — `86` (52 against 44), `89` (92 against 88) and `166` (16
    // against 8) — so `stage` fills a loud tail on those records. Unasserted, that path could
    // stop running and nothing here would notice: the map loads, the phases
    // and the stream identity are all invariant under a synthesis that quietly
    // did nothing.
    //
    // These two are the ONLY numbers in this test that are a property of the
    // repack rather than of the log, which is why they are worth pinning
    // and why a table change moves them.
    assert_eq!(out.counters.synthesised_fields, 1383);
    assert_eq!(out.counters.synthesised_bytes, 7924);

    // The `CtoS` the session emitted, per leg: 145 `RequestLanguage`, 136
    // `AckAggregate`, 144 `ReadyToPlay`. **Opcodes only** -- the log's own `CtoS` lengths are
    // not in the framing Eden emits; see `ReplayCounters::sends`.
    let sent: Vec<u16> = out.counters.sends.iter().map(|(op, _)| *op).collect();
    assert_eq!(
        sent,
        vec![
            eden_network::game::session::CTOS_REQUEST_LANGUAGE,
            eden_network::game::session::CTOS_ACK_AGGREGATE,
            eden_network::game::session::CTOS_READY_TO_PLAY,
            eden_network::game::session::CTOS_REQUEST_LANGUAGE,
            eden_network::game::session::CTOS_ACK_AGGREGATE,
            eden_network::game::session::CTOS_READY_TO_PLAY,
        ],
        "three requests per instance, in order, twice"
    );
}

/// The `align4` prediction, checked over the reference log.
///
/// **Non-circular**: it puts Eden's descriptor table against the log's own
/// `fmt_pack_size` column, which reaches the `P` line through the `len` field. The
/// repack and the decoder share a table; this shares nothing with either.
///
/// **It is asserted over fixed-width messages only.** For a message with an array, a string or a
/// repeat group, `wire_span` gives an interval and the log's column is a *different* quantity —
/// `wire = pack − 2 × arrays`, the column counting an array's count prefix as four bytes where the
/// wire has two.
#[test]
fn the_log_record_lengths_reproduce_edens_own_wire_sizes() {
    let Some(path) = std::env::var_os(LOG_ENV) else {
        assert!(
            std::env::var_os(LOG_REQUIRED_ENV).is_none(),
            "{LOG_REQUIRED_ENV} is set and {LOG_ENV} is not: refusing to \
             report a skip as a pass"
        );
        println!("skipping: {LOG_ENV} is not set");
        return;
    };
    let Ok(log) = std::fs::read_to_string(&path) else {
        assert!(
            std::env::var_os(LOG_REQUIRED_ENV).is_none(),
            "{LOG_REQUIRED_ENV} is set and the log did not open"
        );
        println!("skipping: the log named by {LOG_ENV} did not open");
        return;
    };

    let build = ProtocolBuild::from_build_id(REFERENCE_LOG_BUILD).expect("a known build");
    let mut checked = 0u32;
    let mut opcodes = std::collections::BTreeSet::new();
    for packet in packets(&log) {
        if packet.direction != DIRECTION_STOC {
            continue;
        }
        let Some(format) = build.recv(packet.opcode).filter(|f| f.is_decodable()) else {
            continue;
        };
        let span =
            eden_network::game::descriptor::wire_span(format.fields()).expect("a well-formed list");
        if span.min != span.max {
            continue; // Variable-width; see the doc comment.
        }
        let predicted = usize::try_from(span.max.next_multiple_of(4)).expect("a small size");
        assert_eq!(
            packet.unpacked.len(),
            predicted,
            "StoC {} ({}): logged {} bytes, align4(wire {}) predicts {predicted}",
            packet.opcode,
            format.name(),
            packet.unpacked.len(),
            span.max,
        );
        checked += 1;
        opcodes.insert(packet.opcode);
    }

    // A green result from a check that ran nothing is the failure this guards.
    assert_eq!(opcodes.len(), 30, "30 fixed-width decodable opcodes");
    assert_eq!(checked, 1758, "1,758 records");
}

// --- The variable-width messages --------------------------------------------

/// Runs one record through the staging and the repack, without a link.
///
/// The end-to-end tests above cannot see a wire length, and a wire length is
/// exactly what a dropped or mis-scaled count changes.
fn repacked(opcode: u16, record: &[u8]) -> (Vec<u8>, StageReport) {
    let format = find_recv(opcode).expect("a registered opcode");
    let mut staged = Vec::new();
    let report = stage(format.fields(), record, &mut staged);
    let mut wire = Vec::new();
    Repack {
        opcode,
        fields: format.fields(),
        staged: &staged,
    }
    .encode_into(&mut wire)
    .expect("the record repacks");
    (wire, report)
}

/// Decodes wire bytes back through `eden-network`, requiring the walk to
/// consume every one.
///
/// **`cursor.is_empty()` is the load-bearing half.** A message's extent is
/// implied entirely by its descriptor list, so a surplus byte or a short read
/// is a repack defect and nothing else — and on a live link a surplus byte is
/// unrecoverable, because there is no length prefix to resynchronise from.
fn decoded(wire: &[u8]) -> Vec<Field<'_>> {
    let mut cursor = eden_core::Cursor::new(wire);
    let message = eden_network::game::decode(&mut cursor).expect("the repacked message decodes");
    assert!(
        cursor.is_empty(),
        "the walk left {} surplus bytes",
        cursor.remaining()
    );
    message.fields
}

/// An unpacked struct carrying an **array** at a chosen count: the widened
/// `u32` count slot, then `count * stride` bytes of payload inside the
/// reserve.
fn array_struct(opcode: u16, count: usize) -> Vec<u8> {
    let format = find_recv(opcode).expect("registered");
    let header = Descriptor::new(*format.fields().first().expect("a header descriptor"));
    assert_eq!(header.kind(), Some(FieldKind::ArrayHeader));
    let stride = usize::try_from(header.element_bytes()).expect("a small stride");
    let mut out = zeroed(opcode);
    poke_u32(&mut out, 4, u32::try_from(count).expect("a small count"));
    // Distinguishable payload, so a mis-scaled slice shows up as wrong bytes
    // and not only as a wrong length.
    for byte in 0..count.saturating_mul(stride) {
        out[8usize.saturating_add(byte)] = u8::try_from(byte % 251).expect("under 251");
    }
    out
}

/// **Six variable-width decodable opcodes, round-tripped at a NON-EXTREMAL
/// count.**
///
/// Catches a count dropped, a count copied where a byte length belongs, or a
/// payload sliced at the wrong stride. Each is a change to the **wire length**,
/// which the end-to-end tests cannot see and which this asserts against the
/// grammar written out longhand rather than recomputed from the code under
/// test.
///
/// **The counts are chosen away from both extremes on purpose.** Zero and the
/// declared maximum are the two values a scaling bug most easily produces by
/// accident, so a fixture sitting on either cannot distinguish a correct
/// repack from one that ignores the count entirely.
///
/// **All six, not the four that fail the `align4` prediction.** The prediction
/// governs fixed-width messages; what matters *here* is every message whose
/// extent depends on a count, and `26` and `381` belong to that even though
/// their intervals happen to satisfy `align4(wire_max)`.
///
/// **Scope, stated because this test could be read for more than it says.** It
/// does *not* validate a descriptor list — the repack and the decoder share
/// one table, so that round trip is circular by construction (see the module
/// docs). What it validates is that the **count survives the repack**, which
/// the shared table does not hide: a dropped or mis-scaled count changes the
/// wire length and the recovered elements, whatever the table says.
///
/// It would legitimately go red if a descriptor list in `RECV_TABLE` changed
/// shape, which is a real change and worth a red test.
#[test]
fn every_variable_width_opcode_round_trips_with_its_count_intact() {
    // Counts chosen away from 0 and from each message's declared maximum;
    // see this test's doc comment.
    const GROUPS: usize = 12;
    const ITEMS: usize = 30;
    const UNITS: usize = 7;

    // --- arrays: `u16` count, then `count * stride` bytes ------------------
    for (opcode, count, stride) in [
        (24u16, 5usize, 4usize), // UnlockedHeroInit, arr32(8)
        (29, 100, 4),            // UnlockedSkillInit, arr32(128)
        (406, 700, 1),           // ManifestChunk, arr8(1024)
    ] {
        let (wire, report) = repacked(opcode, &array_struct(opcode, count));
        assert_eq!(
            wire.len(),
            2 + 2 + count * stride,
            "opcode {opcode}: u16 opcode, u16 count, count x stride"
        );
        assert_eq!(report.array_clamps, 0, "opcode {opcode}: nothing to clamp");
        let fields = decoded(&wire);
        let [Field::Array { elements, .. }] = fields.as_slice() else {
            panic!("opcode {opcode} did not decode as one array");
        };
        assert_eq!(elements.len(), count * stride, "opcode {opcode}");
        assert_eq!(
            elements.first().copied(),
            Some(0),
            "opcode {opcode}: the payload slice starts where it should"
        );
        assert_eq!(
            elements.last().copied(),
            Some(u8::try_from((count * stride - 1) % 251).expect("under 251")),
            "opcode {opcode}: the payload slice ends where it should"
        );
    }

    // --- 415 PrefetchBatch: Repeat(16) of {Int(2), Int(4)} -----------------
    //
    // struct: u32 opcode, u32 count, count x {u32 slot, u32 slot}
    // wire:   u16 opcode, u8 count,  count x {u16, u32}
    let mut batch = vec![0u8; 8 + GROUPS * 8];
    poke_u32(&mut batch, 0, 415);
    poke_u32(&mut batch, 4, u32::try_from(GROUPS).expect("small"));
    for group in 0..GROUPS {
        let at = 8usize.saturating_add(group.saturating_mul(8));
        poke_u32(&mut batch, at, 449 + u32::try_from(group).expect("small"));
        poke_u32(&mut batch, at.saturating_add(4), 0x1000);
    }
    let (wire, report) = repacked(415, &batch);
    assert_eq!(wire.len(), 2 + 1 + GROUPS * (2 + 4), "415's wire form");
    assert_eq!(
        report.repeat_rewrites, 0,
        "the declared count already matched"
    );
    let fields = decoded(&wire);
    assert_eq!(
        fields.first(),
        Some(&Field::RepeatCount(u8::try_from(GROUPS).expect("small"))),
        "the count survives as a count and not as a byte length"
    );
    assert_eq!(fields.len(), 1 + GROUPS * 2, "one count plus two per group");
    assert_eq!(
        fields.get(1),
        Some(&Field::Int(449)),
        "the first group's narrow int came through its 2-byte wire width"
    );

    // --- 26 UnlockedItemInit: an Int BEFORE a Repeat(64) of {Int(4)} -------
    //
    // The one shape where a repeat is not the first descriptor, so a walk that
    // assumed it was would mis-place the count.
    let mut init = zeroed(26);
    poke_u32(&mut init, 4, 7); // the leading Int(2) slot
    poke_u32(&mut init, 8, u32::try_from(ITEMS).expect("small"));
    for item in 0..ITEMS {
        poke_u32(
            &mut init,
            12 + item * 4,
            0x2000 + u32::try_from(item).expect("small"),
        );
    }
    init.truncate(12 + ITEMS * 4);
    let (wire, report) = repacked(26, &init);
    assert_eq!(wire.len(), 2 + 2 + 1 + ITEMS * 4, "26's wire form");
    assert_eq!(report.repeat_rewrites, 0);
    let fields = decoded(&wire);
    assert_eq!(fields.first(), Some(&Field::Int(7)), "the leading int");
    assert_eq!(
        fields.get(1),
        Some(&Field::RepeatCount(u8::try_from(ITEMS).expect("small"))),
    );
    assert_eq!(fields.len(), 2 + ITEMS);

    // --- 381 Character: wstr[20], stopping at the NUL ----------------------
    let mut character = zeroed(381);
    for unit in 0..UNITS {
        let at = 4usize.saturating_add(unit.saturating_mul(2));
        character[at] = u8::try_from(65usize + unit).expect("ascii");
        character[at.saturating_add(1)] = 0;
    }
    let (wire, _) = repacked(381, &character);
    assert_eq!(
        wire.len(),
        2 + 2 + UNITS * 2,
        "381's wire form, no NUL on it"
    );
    let fields = decoded(&wire);
    let [Field::Text(text)] = fields.as_slice() else {
        panic!("381 did not decode as one string");
    };
    assert_eq!(text.len(), UNITS * 2, "the units before the terminator");
}

/// A string field short by **less than its own width** comes back **empty**,
/// and the real bytes the record did hold are discarded with the missing ones.
///
/// Catches the policy silently changing. `Stager::field` synthesises a
/// partially present field **whole**, so a `wstr` truncated mid-slot yields the
/// terminator and nothing else. That is the behaviour the module docs describe
/// for `86 ClassMonster` and `89 ClassPlayer`, and it is worth a test because
/// **nothing else can go red on it**: an empty string is a legitimate string,
/// the record still decodes, and every count still reconciles.
///
/// **The direction that matters is the one this guards against.** If someone
/// "improves" the policy to keep the present half, a prefix of a real player's
/// character name starts reaching whatever renders or logs a replay. Here the
/// policy is load-bearing for **privacy** and merely convenient for
/// correctness, which is the opposite of how it reads.
///
/// `381 Character` stands in for `89`: both are a `wstr` whose slot is the
/// tail of the struct, and `381`'s record is synthetic so no log byte is
/// involved.
#[test]
fn a_string_truncated_mid_slot_comes_back_empty_and_loses_what_was_there() {
    const UNITS: usize = 6;

    // A full record: `wstr[20]` at +0x04, six units then the terminator.
    let mut full = zeroed(STOC_CHARACTER);
    for unit in 0..UNITS {
        let at = 4usize.saturating_add(unit.saturating_mul(2));
        full[at] = u8::try_from(65usize + unit).expect("ascii");
    }
    let (wire, report) = repacked(STOC_CHARACTER, &full);
    let fields = decoded(&wire);
    let [Field::Text(text)] = fields.as_slice() else {
        panic!("381 is one string");
    };
    assert_eq!(
        text.len(),
        UNITS * 2,
        "the whole name, when the slot is whole"
    );
    assert_eq!(report.synthesised_fields, 0);

    // The same record, four bytes short of the struct -- so the slot is
    // PARTIALLY present: 36 of its 40 bytes are there, name and all.
    let mut short = full.clone();
    short.truncate(short.len().saturating_sub(4));
    assert!(
        short.len() > 4 + UNITS * 2,
        "the fixture's premise: every name byte is still in the record"
    );

    let (wire, report) = repacked(STOC_CHARACTER, &short);
    let fields = decoded(&wire);
    let [Field::Text(text)] = fields.as_slice() else {
        panic!("381 is one string");
    };
    assert!(
        text.is_empty(),
        "a partially present string is synthesised WHOLE, so it comes back \
         empty -- and the {} name bytes the record still held are discarded \
         with it",
        UNITS * 2
    );
    assert_eq!(report.synthesised_fields, 1, "one field, not four bytes");
    assert_eq!(
        report.synthesised_bytes, 40,
        "the whole 20-unit slot is counted, not the 4 bytes that were missing"
    );
}

/// **Every decodable opcode carrying a string, classified by whether its
/// record reaches its struct — with the list COMPUTED rather than written
/// out.**
///
/// Catches a name-bearing message being added to, or removed from, the set
/// whose names survive staging intact. That set is what anything reading a name
/// off the replay depends on, and what the module docs' privacy table states.
///
/// The list includes **`381`**, which carries the player's own character name.
///
/// The list here is computed from `RECV_TABLE` — *every* decodable row with a `WStr`
/// descriptor, 87 of them — and only the **classification**
/// is asserted. A new string-bearing row cannot be missed by omission; it
/// either lands in the surviving set and this goes red, or it does not and
/// this stays green.
///
/// **Classified PER FIELD, not per record.** A string need not be the last
/// field: `392 CreationComplete` is short by 4 at its tail, yet its `wstr[20]`
/// at `+0x14` — the new character's name — lies wholly inside the record and
/// **survives**. So a string survives staging iff its whole slot (`offset +
/// 2·param`) lies inside `align4(wire_max)`.
///
/// It goes red when `eden-network` adds or changes a
/// string-bearing list, which is exactly when the docs' table needs re-deriving
/// and the only moment anyone would look.
#[test]
fn every_string_bearing_opcode_is_classified_by_whether_its_record_reaches_its_struct() {
    let (surviving, lost) = string_survival();
    assert!(
        surviving.len() + lost.len() >= 87,
        "fewer rows than before: {} decodable rows with a string",
        surviving.len() + lost.len()
    );

    // **The claim.** A string in each of these reaches the replay whole.
    assert_eq!(
        surviving,
        vec![
            14, 22, 48, 49, 51, 61, 73, 76, 80, 84, 88, 93, 96, 122, 126, 128, 155, 158, 165, 175,
            178, 180, 185, 187, 189, 192, 243, 246, 253, 265, 266, 267, 275, 282, 287, 288, 289,
            291, 295, 296, 297, 298, 299, 303, 312, 314, 352, 353, 354, 376, 381, 384, 386, 387,
            388, 389, 392, 402, 412, 416, 419, 422, 431, 435, 437, 468, 478, 484,
        ],
        "the set of string-bearing opcodes whose strings survive staging has \
         changed; re-derive the module docs' privacy table before editing this list"
    );

    // And the ones whose every string is lost, including `86` and `89`.
    // Asserted beside the yes-cases because a check that only looks where the
    // answer is yes cannot tell a coincidence from a law.
    assert_eq!(
        lost,
        vec![
            86, 89, 95, 116, 141, 151, 197, 258, 263, 373, 375, 413, 420, 428, 429, 430, 443, 447,
            473
        ]
    );
}

/// Per string-bearing decodable opcode: whether any `WStr` slot lies wholly
/// inside the logger's record (`align4(wire_max)`). Strings inside a repeat
/// group are never counted as surviving (their offset varies).
#[allow(clippy::arithmetic_side_effects)] // table-bounded (< MSG_MAX_BUFFER_SIZE)
fn string_survival() -> (Vec<u16>, Vec<u16>) {
    let mut surviving = Vec::new();
    let mut lost = Vec::new();
    for format in &RECV_TABLE {
        if !format.is_decodable()
            || !format
                .fields()
                .iter()
                .any(|&raw| Descriptor::new(raw).kind() == Some(FieldKind::WStr))
        {
            continue;
        }
        let span = eden_network::game::descriptor::wire_span(format.fields()).expect("well-formed");
        let record = span.max.next_multiple_of(4);
        let mut offset = 4u32; // the opcode dword
        let mut any = false;
        let mut index = 0;
        let fields = format.fields();
        while let Some(&raw) = fields.get(index) {
            let d = Descriptor::new(raw);
            match d.kind().expect("the table validates") {
                FieldKind::Repeat => break,
                FieldKind::ArrayHeader => {
                    offset += 4 + d.param() * d.element_bytes();
                    index += 2;
                    continue;
                }
                FieldKind::WStr => {
                    let size = 2 * d.param();
                    any |= offset + size <= record;
                    offset += size;
                }
                _ => offset += d.unpacked_bytes().expect("sized"),
            }
            index += 1;
        }
        if any {
            surviving.push(format.opcode);
        } else {
            lost.push(format.opcode);
        }
    }
    (surviving, lost)
}

/// Per opcode: no string that survives staging reaches a `Debug`.**
///
/// For every opcode [`string_survival`] says carries a surviving string, a
/// record with a marker in **every** string slot is put into one instance,
/// the log is replayed, and the replay's rendering is searched for the marker's decimal
/// and hex forms. The replay's outputs are numbers by construction; this is
/// what stops a future field (a sample of decoded messages, say) from
/// changing that quietly — and the injected count is what shows it covers
/// every surviving row.
#[test]
#[allow(clippy::arithmetic_side_effects, clippy::cast_possible_truncation)] // table-bounded
fn no_surviving_string_reaches_a_replays_debug() {
    const MARK: u16 = 0x7A7A; // decimal 31354
    let (surviving, _) = string_survival();
    let population = surviving.len() as u64;
    let mut log = String::new();
    log.push_str(&instance_request(1, ctoa::REQUEST_GAME_INSTANCE));
    log.push_str(&instance(10, 111_111, 100.0, 200.0, 0));
    let without = replay_log_as(&log, FIXTURE_BUILD).expect("the instance replays");
    for (seq, opcode) in (90..).zip(surviving) {
        let format = find_recv(opcode).expect("registered");
        let mut record_bytes = zeroed(opcode);
        let mut offset = 4usize;
        let mut index = 0;
        let fields = format.fields();
        while let Some(&raw) = fields.get(index) {
            let d = Descriptor::new(raw);
            match d.kind().expect("the table validates") {
                FieldKind::Repeat => break,
                FieldKind::ArrayHeader => {
                    offset += 4 + (d.param() * d.element_bytes()) as usize;
                    index += 2;
                    continue;
                }
                FieldKind::WStr => {
                    // `param - 1` marker units, then the NUL already there.
                    for unit in 0..(d.param() as usize - 1) {
                        let at = offset + 2 * unit;
                        record_bytes[at..at + 2].copy_from_slice(&MARK.to_le_bytes());
                    }
                    offset += 2 * d.param() as usize;
                }
                _ => offset += d.unpacked_bytes().expect("sized") as usize,
            }
            index += 1;
        }
        log.push_str(&record(seq, DIRECTION_STOC, opcode, &record_bytes));
    }
    let out = replay_log_as(&log, FIXTURE_BUILD).expect("every record stages");
    assert_eq!(
        out.counters.injected,
        without.counters.injected + population,
        "every surviving row was exercised"
    );
    assert_eq!(out.counters.link.decoded, out.counters.injected);
    let rendered = format!("{out:?}");
    for forbidden in ["31354", "7a7a", "7A7A", "zz"] {
        assert!(!rendered.contains(forbidden), "{forbidden} reached a Debug");
    }
}

/// **The stall `415`'s rewrite exists to prevent, demonstrated.**
///
/// Copying the declared
/// count makes the decoder demand thirty-two bytes that do not exist and
/// return `Cursor`, whose meaning on a live link is *"need more bytes"* — on a
/// replay a stall that presents as a hang rather than as a failure.
///
/// **This is aimed at the decoder rather than at the replay**, so it
/// establishes that the hazard is real rather than that this code avoids it.
/// Without it, `repeat_rewrites == 1` says a counter moved and nothing about
/// why the counter needed to exist.
#[test]
fn copying_a_declared_repeat_count_stalls_the_decoder() {
    // The wire form `415` would take if the repack copied 16 and emitted the
    // twelve groups it actually had.
    let mut wire = Vec::new();
    wire.extend_from_slice(&415u16.to_le_bytes());
    wire.push(16);
    for group in 0..12u16 {
        wire.extend_from_slice(&(449 + group).to_le_bytes());
        wire.extend_from_slice(&0x1000u32.to_le_bytes());
    }

    let mut cursor = eden_core::Cursor::new(&wire);
    let err = eden_network::game::decode(&mut cursor)
        .expect_err("sixteen groups were declared and twelve are present");
    assert!(
        matches!(err, eden_network::game::GameDecodeError::Cursor(_)),
        "the stall is a Cursor error -- 'need more bytes' on a live link, a \
         silent early stop on a replay. Got {err:?}"
    );

    // And the rewritten form, which is the same twelve groups with an honest
    // count, decodes to completion.
    let mut fixed = wire.clone();
    fixed[2] = 12;
    let mut cursor = eden_core::Cursor::new(&fixed);
    eden_network::game::decode(&mut cursor).expect("twelve declared, twelve present");
    assert!(cursor.is_empty());
}
