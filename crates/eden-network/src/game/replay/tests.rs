use super::{Loopback, ReplayError, Transcript};
use crate::game::build::{BUILD_38833, BUILD_38967};
use crate::game::ctos::CTOS_PING_REPLY;
use crate::game::session::{CTOS_ACK_AGGREGATE, CTOS_READY_TO_PLAY, CTOS_REQUEST_LANGUAGE};

/// The three load requests, in the order the client sends them.
const LOAD_REQUESTS: [u16; 3] = [
    CTOS_REQUEST_LANGUAGE,
    CTOS_ACK_AGGREGATE,
    CTOS_READY_TO_PLAY,
];
use crate::game::connect::GameConnectHeader;
use crate::game::error::GameDecodeError;
use crate::game::mock::{MockError, MockGameServer, MockScript};
use crate::game::session::{GameSessionConfig, GameSessionError, Phase};
use crate::game::typed::{AgentId, Coord, GameMessage};

fn config() -> GameSessionConfig {
    config_for(BUILD_38833)
}

fn config_for(build_id: u32) -> GameSessionConfig {
    GameSessionConfig::new(
        GameConnectHeader {
            build_id,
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

fn loaded() -> Loopback {
    let mut lb = Loopback::new(config(), MockScript::default()).expect("a known build");
    lb.connect().expect("the load runs");
    lb
}

/// Build 38967 on both sides: the load runs over the shifted wire numbers
/// (`405 LoadMap` is 406 there, `409 MapData` is 410 with a seventh field)
/// and the session sees the same canonical messages as under 38833. Across
/// builds it does not load, and an unknown build is refused up front.
#[test]
fn a_38967_load_runs_over_the_shifted_numbering() {
    let script = MockScript {
        build_id: BUILD_38967,
        ..MockScript::default()
    };
    let mut lb = Loopback::new(config_for(BUILD_38967), script.clone()).expect("known");
    lb.connect().expect("the 38967 load runs");
    assert_eq!(lb.session().phase(), Phase::InWorld);
    assert_eq!(lb.server().received(), &LOAD_REQUESTS);
    let messages = lb.take_messages();
    assert!(
        messages
            .iter()
            .any(|m| matches!(m, GameMessage::MapData { tail: Some(0), .. }))
    );
    let canonical = loaded().take_messages();
    assert_eq!(messages.len(), canonical.len(), "the same messages");

    let mut crossed = Loopback::new(config(), script).expect("known");
    let crossed_ok = crossed.connect().is_ok() && crossed.session().phase() == Phase::InWorld;
    assert!(!crossed_ok, "a 38833 session must not load a 38967 stream");

    assert!(matches!(
        // A literal on purpose: an unknown build.
        Loopback::new(config_for(38881), MockScript::default()),
        Err(ReplayError::Session(GameSessionError::UnknownBuild(_)))
    ));
}

/// Offline, the redirect's connection reaches a loaded map whose agents are
/// created, drawn (appearance messages) and then move.
#[test]
fn a_loopback_load_reaches_a_map_with_agents_that_move() {
    let mut lb = loaded();
    let script = MockScript::default();

    // The session answered exactly the three load requests, in order.
    assert_eq!(lb.session().phase(), Phase::InWorld);
    assert_eq!(lb.server().received(), &LOAD_REQUESTS);
    let load = lb.session().map_load().expect("405 arrived");
    assert_eq!(load.map_file_id, script.map_file_id);
    assert_eq!(
        load.spawn(),
        (script.spawn.x, script.spawn.y),
        "the spawn point"
    );

    let messages = lb.take_messages();
    // Every agent was created: the player and both NPCs.
    let created: Vec<AgentId> = messages
        .iter()
        .filter_map(|m| match m {
            GameMessage::AgentCreate(c) => Some(c.agent),
            _ => None,
        })
        .collect();
    assert_eq!(created, [AgentId(11), AgentId(101), AgentId(102)]);
    // An NPC's model pieces arrived for drawing.
    assert!(messages.iter().any(|m| matches!(
        m,
        GameMessage::MonsterComposite(c) if c.pieces() == [0x0001_0001, 0x0002_0001]
    )));
    // The instance clock is seeded before EnterWorld, which ends the load.
    let clock = messages
        .iter()
        .position(|m| matches!(m, GameMessage::InstanceClock { age_ms: 494_312 }))
        .expect("31");
    assert_eq!(messages.last(), Some(&GameMessage::EnterWorld));
    assert!(clock < messages.len() - 1);
    // Untyped traffic was decoded and walked, not fatal (`381`; `353` is typed now).
    assert!(messages.contains(&GameMessage::Other {
        opcode: crate::game::opcode::StocOpcode::Character.code()
    }));
    assert!(lb.session().unhandled() > 0);

    // The world runs: a tick advances the clock and starts both patrols.
    lb.tick(100).expect("tick");
    let messages = lb.take_messages();
    assert_eq!(messages[0], GameMessage::ClockAdvance { delta_ms: 100 });
    let moving: Vec<(AgentId, Coord)> = messages
        .iter()
        .filter_map(|m| match m {
            GameMessage::AgentMovePath {
                agent, destination, ..
            } => Some((*agent, *destination)),
            _ => None,
        })
        .collect();
    assert_eq!(moving.len(), 2);
    assert_eq!(moving[0].1, script.npcs[0].patrol_to);

    // Five seconds later the server pings, the session answers with
    // `CtoS 9`, and stays in the world.
    lb.tick(5000).expect("tick");
    let messages = lb.take_messages();
    assert!(messages.contains(&GameMessage::PingRequest));
    assert!(messages.contains(&GameMessage::PingResult { value: 20 }));
    assert_eq!(
        lb.server().received(),
        &[
            CTOS_REQUEST_LANGUAGE,
            CTOS_ACK_AGGREGATE,
            CTOS_READY_TO_PLAY,
            CTOS_PING_REPLY
        ]
    );
    assert_eq!(lb.session().phase(), Phase::InWorld);

    // The player's move order is answered.
    let target = Coord {
        x: script.spawn.x + 100.0,
        y: script.spawn.y,
    };
    lb.move_to(target).expect("move");
    assert_eq!(
        lb.take_messages(),
        [GameMessage::AgentMovePath {
            agent: AgentId(11),
            destination: target,
            plane: 0,
            current_plane: 0,
        }]
    );
}

/// The keyboard's sends reach the mock server: `61` walks the player to
/// `point + delta`, `71` to the stop point; both are recorded in order.
#[test]
fn a_directional_move_and_a_stop_are_answered() {
    let mut lb = loaded();
    lb.tick(700).expect("tick");
    let _ = lb.take_messages();
    let here = Coord { x: 10.0, y: 20.0 };
    lb.move_dir(here, Coord { x: 768.0, y: 0.0 }, 1)
        .expect("move");
    lb.stop_at(Coord { x: 300.0, y: 20.0 }).expect("stop");
    let ends: Vec<Coord> = lb
        .take_messages()
        .into_iter()
        .filter_map(|m| match m {
            GameMessage::AgentMovePath { destination, .. } => Some(destination),
            _ => None,
        })
        .collect();
    assert_eq!(
        ends,
        [Coord { x: 778.0, y: 20.0 }, Coord { x: 300.0, y: 20.0 }]
    );
    let received = lb.server().received();
    assert_eq!(
        &received[received.len() - 2..],
        &[
            crate::game::ctos::CTOS_ORDER_MOVE_DIR,
            crate::game::ctos::CTOS_ORDER_STOP
        ]
    );
}

/// `CtoS 64` (turning in place) reaches the
/// mock in the world, unanswered; before the world the session refuses it.
///
/// Catches the session sending a rotation outside `InWorld`, or the mock
/// refusing `64` (a `MockError` here).
#[test]
fn a_rotation_reaches_the_mock_in_the_world_only() {
    let mut early = Loopback::new(config(), MockScript::default()).expect("a known build");
    assert!(
        early.order_rotate(f32::INFINITY, 1.0).is_err(),
        "no rotation before the world"
    );
    let mut lb = loaded();
    let _ = lb.take_messages();
    lb.order_rotate(f32::NEG_INFINITY, 0.5).expect("turning");
    lb.order_rotate(1.25, 1.0).expect("stopping at a facing");
    assert!(lb.take_messages().is_empty(), "the mock does not answer 64");
    let received = lb.server().received();
    assert_eq!(
        &received[received.len() - 2..],
        &[
            crate::game::ctos::CTOS_ORDER_ROTATE,
            crate::game::ctos::CTOS_ORDER_ROTATE
        ]
    );
}

/// A recorded run replays to the same typed messages and the same sends.
#[test]
fn a_recorded_transcript_replays_to_the_same_messages() {
    let mut lb = loaded();
    lb.tick(700).expect("tick");
    lb.tick(5000).expect("a server ping");
    lb.move_to(Coord { x: 1.0, y: 2.0 }).expect("move");
    let text = lb.transcript();
    assert!(
        text.contains("C 145\n") && text.contains("C 144\n") && text.contains("C 9\n"),
        "{text}"
    );

    let transcript = Transcript::parse(&text).expect("parses");
    let (session, observed) = transcript.run(config()).expect("replays");
    assert_eq!(session.phase(), Phase::InWorld);
    // The caller's move order is a comment in the transcript, and its answer
    // is server bytes, so the replayed messages are the loopback's exactly.
    assert_eq!(observed.messages, lb.observed().messages);
    assert_eq!(observed.sends.len(), 4, "145, 136, 144 and the ping reply");
}

/// A send the transcript does not expect, a missing send, and a wrong one
/// are three distinguishable failures naming the line.
#[test]
fn a_transcript_whose_sends_disagree_names_the_line() {
    let text = loaded().transcript();

    let wrong = text.replacen("C 136", "C 137", 1);
    let line = wrong.lines().position(|l| l == "C 137").expect("present") + 1;
    assert!(matches!(
        Transcript::parse(&wrong).expect("parses").run(config()),
        Err(ReplayError::Mismatch { line: l, expected: 137, sent: Some(136) }) if l == line
    ));

    let dropped = text.replacen("C 144\n", "", 1);
    assert!(matches!(
        Transcript::parse(&dropped).expect("parses").run(config()),
        Err(ReplayError::Unexpected { opcode: 144 })
    ));

    let extra = format!("{text}C 13\n");
    assert!(matches!(
        Transcript::parse(&extra).expect("parses").run(config()),
        Err(ReplayError::Mismatch {
            expected: 13,
            sent: None,
            ..
        })
    ));
}

/// Malformed transcript text is refused with its line number.
#[test]
fn malformed_transcript_lines_are_refused() {
    for (text, line) in [
        ("S 0\n", 1),        // odd hex
        ("# ok\nS zz\n", 2), // not hex
        ("C 70000\n", 1),    // over u16
        ("X 00\n", 1),       // unknown record
        ("\n\nC\n", 3),      // no opcode
    ] {
        assert!(
            matches!(Transcript::parse(text), Err(ReplayError::Parse { line: l }) if l == line),
            "{text:?}"
        );
    }
    assert!(Transcript::parse("# only a comment\n\n").is_ok());
}

/// Server bytes that are not a registered opcode stop the session exactly
/// where they occur, with the client's own distinguishable error.
#[test]
fn an_unregistered_opcode_in_the_stream_is_fatal_and_distinguishable() {
    let text = loaded().transcript();
    // 474 is one of the five unregistered numbers; splice it in right after
    // the key frame, before the opening set.
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let key = lines
        .iter()
        .position(|l| l.starts_with("S 0016"))
        .expect("the key frame");
    lines.insert(key + 1, "S da01".to_owned());
    let spliced = lines.join("\n");
    let err = Transcript::parse(&spliced)
        .expect("parses")
        .run(config())
        .expect_err("fatal");
    assert!(
        matches!(
            err,
            ReplayError::Session(GameSessionError::Decode(
                GameDecodeError::UnregisteredOpcode { opcode: 474 }
            ))
        ),
        "{err:?}"
    );
}

/// A transcript that ends mid-message is not an error: the rest never came.
#[test]
fn a_transcript_cut_mid_message_leaves_the_load_incomplete() {
    let text = loaded().transcript();
    let mut lines: Vec<&str> = text.lines().collect();
    let last_server = lines
        .iter()
        .rposition(|l| l.starts_with("S "))
        .expect("server bytes");
    // Six hex digits: `398`'s two bytes and the last byte of the message
    // before it, so the stream ends inside a message.
    let cut = &lines[last_server][..lines[last_server].len() - 6];
    lines[last_server] = cut;
    let (session, observed) = Transcript::parse(&lines.join("\n"))
        .expect("parses")
        .run(config())
        .expect("a prefix is not an error");
    assert_eq!(session.phase(), Phase::MapLoaded, "398 never arrived");
    assert!(!observed.messages.contains(&GameMessage::EnterWorld));
}

/// The mock refuses what a server would: a wrong build, a malformed public
/// frame, a `CtoS` it has no length for, and a request out of order.
#[test]
fn the_mock_refuses_malformed_client_input() {
    let header = |build: u32| {
        let mut h = config().header;
        h.build_id = build;
        h.to_bytes()
    };
    let mut server = MockGameServer::new(MockScript::default());
    assert!(matches!(
        server.receive(&header(1)),
        Err(MockError::Header { build_id: 1, .. })
    ));

    let mut server = MockGameServer::new(MockScript::default());
    server.receive(&header(38833)).expect("header");
    assert_eq!(server.receive(&[0x03, 0x04]), Err(MockError::PublicFrame));

    let mut server = MockGameServer::new(MockScript::default());
    server.receive(&header(38833)).expect("header");
    let outs = server.receive(&[0x00, 0x03, 0xAA]).expect("keyed");
    assert_eq!(outs.len(), 2, "the key frame and the opening set");
    assert_eq!(
        server.receive(&(0x8000u16 | 0x03e7).to_le_bytes()),
        Err(MockError::UnknownCtoS { opcode: 999 })
    );

    let mut server = MockGameServer::new(MockScript::default());
    server.receive(&header(38833)).expect("header");
    server.receive(&[0x00, 0x03, 0xAA]).expect("keyed");
    assert_eq!(
        server.receive(&(0x8000u16 | 0x0088).to_le_bytes()),
        Err(MockError::OutOfOrder { opcode: 136 })
    );
}

/// The `game_stream` fuzz target's properties, run deterministically over a
/// few thousand pseudo-random streams so they hold on every `cargo test`,
/// not only under `cargo fuzz`: no panic, the typed layer accepts every
/// message the walker accepts, and nothing is accepted after a fatal error.
#[test]
#[allow(clippy::cast_possible_truncation)] // truncating a PRNG word is the point
fn pseudo_random_streams_never_panic_and_stop_for_good() {
    use crate::game::session::{Event, GameSession};
    use crate::game::table::RECV_TABLE;

    let registered: Vec<u16> = RECV_TABLE
        .iter()
        .filter(|f| f.is_registered())
        .map(|f| f.opcode)
        .collect();
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut fatal = 0;
    for _ in 0..3000 {
        let opcode = registered[(next() % registered.len() as u64) as usize];
        let len = (next() % 400) as usize;
        let mut stream = opcode.to_le_bytes().to_vec();
        stream.extend((0..len).map(|_| next() as u8));
        let segment = (next() % 17) as usize + 1;

        let mut session = GameSession::new(config()).expect("a known build");
        session.handle(Event::Connected).expect("connect");
        let mut key = vec![0x00, 0x16];
        key.extend_from_slice(&[0; 20]);
        session.handle(Event::Received(&key)).expect("key frame");
        let mut stopped = false;
        for chunk in stream.chunks(segment) {
            let result = session.handle_observed(Event::Received(chunk), &mut |m| {
                GameMessage::from_message(m).expect("typed");
            });
            assert!(!stopped || result.is_err(), "accepted after a fatal error");
            if result.is_err() {
                stopped = true;
                fatal += 1;
            }
        }
    }
    assert!(
        fatal > 0,
        "random bytes hit an unregistered opcode sometimes"
    );
}
