use super::{
    AgentCreate, AgentId, BuffMessage, ChatText, CinematicMessage, CommChannel, ConfigValue, Coord,
    EncodedText, GameMessage, GuildTag, HeroData, ItemMessage, MapMessage, MonsterClass,
    MonsterComposite, PlayerClass, PlayerName, Redirect, SenderName, SystemText, TypedError,
};
use crate::game::decode::{Field, Message, decode};
use crate::game::descriptor::{Descriptor, FieldKind};
use crate::game::error::GameDecodeError;
use crate::game::opcode::StocOpcode;
use crate::game::session::MapLoad;
use crate::game::table::RECV_TABLE;
use eden_core::Cursor;

/// The opcodes [`GameMessage::from_message`] leaves [`GameMessage::Other`]:
/// the session, creation or the map join read them.
const UNTYPED: [StocOpcode; 8] = [
    StocOpcode::Character,
    StocOpcode::CreationComplete,
    StocOpcode::CreationDataBegin,
    StocOpcode::CreationDataEnd,
    StocOpcode::CreationError,
    StocOpcode::ManifestChunk,
    StocOpcode::ManifestComplete,
    StocOpcode::ManifestPhase,
];

/// Every opcode the typed layer types.
fn typed_opcodes() -> impl Iterator<Item = StocOpcode> {
    StocOpcode::ALL
        .iter()
        .copied()
        .filter(|op| !UNTYPED.contains(op))
}

/// The unit every per-module sample's text starts with, so
/// [`no_sample_prints_its_text`] can look for it in `Debug` (`31354`).
pub(super) const MARK: u16 = 0x7A7A;

/// A two-unit text, [`MARK`] then `n`: distinct per field by `n`.
pub(super) fn marked(n: u16) -> EncodedText {
    EncodedText(vec![MARK, n])
}

pub(super) fn typed(wire: &[u8]) -> GameMessage {
    let mut cursor = Cursor::new(wire);
    let message = decode(&mut cursor).expect("decodes");
    assert!(cursor.is_empty(), "opcode {} left bytes", message.opcode());
    GameMessage::from_message(&message).expect("types")
}

fn create() -> AgentCreate {
    AgentCreate {
        agent: AgentId(7),
        model: 0x2000_0123,
        agent_type: 1,
        flags: 9,
        position: Coord {
            x: -8329.79,
            y: 14504.88,
        },
        plane: 5,
        direction: Coord { x: 0.6, y: 0.8 },
        facing: 1,
        max_speed: 288.0,
        move_speed: 1.0,
        radius: 12.0,
        team_token: 0x706c_6179,
        team_radius: 2.0,
        stop_movement: 3,
        stop_rotation: 4,
        time: 497_443,
        path_around_count: 6,
        velocity: Coord { x: 7.0, y: 8.0 },
        target: Coord {
            x: f32::INFINITY,
            y: f32::INFINITY,
        },
        target_plane: 9,
        move_target: 10,
        segment: Coord { x: 11.0, y: 12.0 },
        segment_plane: 13,
    }
}

/// One sample per typed opcode, with every field non-default where the
/// field can carry it, so a transposed pair shows up.
#[allow(clippy::too_many_lines)]
fn samples() -> Vec<GameMessage> {
    let mut all = base_samples();
    all.extend(super::skill::tests::samples());
    all.extend(super::party::tests::samples());
    all.extend(super::buff::tests::samples());
    all.extend(super::item::tests::samples());
    all.extend(super::trade::tests::samples());
    all.extend(super::mission::tests::samples());
    all.extend(super::quest::tests::samples());
    all.extend(super::title::tests::samples());
    all.extend(super::interact::tests::samples());
    all.extend(super::maps::tests::samples());
    all.extend(super::notify::tests::samples());
    all.extend(super::misc::tests::samples());
    all
}

/// The wire of every sample.
fn sample_wires() -> Vec<Vec<u8>> {
    samples()
        .iter()
        .map(|s| s.to_wire().expect("encodes"))
        .collect()
}

/// `350`'s and `353`'s sample bytes relabelled `351` and `354`.
fn reset_wires() -> [(u16, Vec<u8>); 2] {
    let low = super::item::tests::low(0x0a0b_0001);
    let high = super::item::tests::high(0xa01);
    [
        (351, GameMessage::Item(ItemMessage::DetailLow(low))),
        (354, GameMessage::Item(ItemMessage::DetailAll(low, high))),
    ]
    .map(|(op, message)| {
        let mut wire = message.to_wire().expect("encodes");
        wire[..2].copy_from_slice(&u16::to_le_bytes(op));
        (op, wire)
    })
}

#[allow(clippy::too_many_lines)]
fn base_samples() -> Vec<GameMessage> {
    let a = AgentId(0x0102_0304);
    vec![
        GameMessage::PingRequest,
        GameMessage::PingResult { value: 20 },
        GameMessage::SystemText(SystemText {
            reason: 0x76,
            value: 3,
            str1: ChatText(vec![0x41, 0x42]),
            str2: ChatText(vec![]),
        }),
        GameMessage::ChatChunk(ChatText(vec![0x108, 0x107, 0x41, 0x1])),
        GameMessage::ChatFinalize {
            player: 6,
            channel: CommChannel(10),
        },
        GameMessage::ChatFinalizeAgent {
            agent: AgentId(12),
            channel: CommChannel(3),
            name: SenderName(vec![0x41; 7]),
        },
        GameMessage::ChatFinalizeExternal {
            channel: CommChannel(9),
            name: SenderName(vec![0x42; 31]),
            guild_tag: GuildTag(vec![0x43; 5]),
        },
        GameMessage::ChatFinalizePlayer {
            player: 2,
            channel: CommChannel(11),
        },
        GameMessage::Undelivered { ring_index: 15 },
        GameMessage::Disconnect { code: 3 },
        GameMessage::Redirect(Redirect {
            address: [9; 24],
            words: [1, 2, 3, 4, 5, 6],
        }),
        GameMessage::ChapterMask([1, 2, 3, 4]),
        GameMessage::ConfigEnd,
        GameMessage::Config {
            key: marked(0xc01),
            value: ConfigValue::Float(1.5),
        },
        GameMessage::Config {
            key: marked(0xc02),
            value: ConfigValue::String(marked(0xc03)),
        },
        GameMessage::Config {
            key: marked(0xc04),
            value: ConfigValue::Unsigned(0x0c01_0001),
        },
        GameMessage::Reporter {
            agent: AgentId(0x16),
            flags: 3,
        },
        GameMessage::AgentSyncCheck {
            agent: AgentId(0x0c01_0002),
            value: 0x0c01_0003,
        },
        GameMessage::AgentClass {
            agent: AgentId(0x0c01_0004),
            class: 0x0c01_0005,
        },
        GameMessage::Reconnect {
            agent: AgentId(0x0c01_0006),
            map_id: 0xd6,
            bytes: [1, 2, 3],
            word_10: 0x0c01_0007,
            load: MapLoad {
                map_file_id: 156_827,
                spawn_x_bits: (-1234.5f32).to_bits(),
                spawn_y_bits: 678.25f32.to_bits(),
                plane: 4,
                unknown0: 0x7f,
                unknown1: 5,
                trailer: [8, 7, 6, 5, 4, 3, 2, 1],
            },
            name: PlayerName(vec![MARK, 0xc05, 0xc06]),
        },
        GameMessage::MapData {
            agent: AgentId(11),
            map_id: 449,
            bytes: [1, 2, 3],
            word_10: 77,
            tail: None,
        },
        GameMessage::StartLocation { value: 3 },
        GameMessage::MusicCue { cue: 11 },
        GameMessage::LoadMap(MapLoad {
            map_file_id: 214_476,
            spawn_x_bits: (-8329.79f32).to_bits(),
            spawn_y_bits: 14504.88f32.to_bits(),
            plane: 2,
            unknown0: 185,
            unknown1: 1,
            trailer: [1, 2, 3, 4, 5, 6, 7, 8],
        }),
        GameMessage::EnterWorld,
        GameMessage::TeamToken { token: 42 },
        GameMessage::MissionUnlock {
            map_id: 449,
            flag: 1,
        },
        GameMessage::InstanceClock { age_ms: 494_312 },
        GameMessage::ClockAdvance { delta_ms: 21 },
        GameMessage::AgentCreate(create()),
        GameMessage::AgentDestroy { agent: a },
        GameMessage::AgentBlank { agent: a },
        GameMessage::AgentTeamToken { agent: a, token: 9 },
        GameMessage::AgentFlags { agent: a, flags: 5 },
        GameMessage::AgentPoint {
            agent: a,
            point: Coord { x: 1.0, y: 2.0 },
            plane: 17,
        },
        GameMessage::AgentMovePath {
            agent: a,
            destination: Coord { x: -3.5, y: 4.25 },
            plane: 12,
            current_plane: 6,
        },
        GameMessage::AgentMoveTarget {
            agent: a,
            target: Coord { x: 5.0, y: 6.0 },
            plane: 1,
            current_plane: 2,
            move_target: 3,
        },
        GameMessage::AgentMoveAbort { agent: a },
        GameMessage::AgentMaxSpeed {
            agent: a,
            max_speed: 300.0,
        },
        GameMessage::AgentMoveType {
            agent: a,
            move_speed: 0.75,
            facing: 1,
        },
        GameMessage::AgentDirection {
            agent: a,
            direction: Coord { x: 0.0, y: -1.0 },
            facing: 4,
        },
        GameMessage::AgentRotation {
            agent: a,
            angle: -3.08,
            rate: 2.0944,
        },
        GameMessage::AgentRotateAbort { agent: a },
        GameMessage::MonsterClass(MonsterClass {
            npc_id: 0x123,
            words: [1, 2, 3, 4, 5],
            bytes: [6, 7],
            name: EncodedText(vec![0x8101, 0x1234, 0x0001]),
        }),
        GameMessage::MonsterComposite(MonsterComposite {
            npc_id: 0x123,
            len: 3,
            file_ids: [10, 20, 30, 0, 0, 0, 0, 0],
        }),
        GameMessage::PlayerClass(PlayerClass {
            player: 4,
            agent: a,
            appearance: 0x1234_5678,
            byte_10: 3,
            words_14: [5, 6],
            name: PlayerName(vec![u16::from(b'A'), u16::from(b'b')]),
        }),
        GameMessage::PlayerBlank { player_number: 6 },
        GameMessage::EquipInitMonster {
            agent: a,
            words: [1, 2],
        },
        GameMessage::EquipInitPlayer {
            agent: a,
            slots: [1, 2, 3, 4, 5, 6, 7, 8, 9],
        },
        GameMessage::EquipUpdate {
            agent: a,
            words: [3, 4],
        },
        GameMessage::MonsterScale {
            agent: a,
            scale: 0x6400_0000,
        },
        GameMessage::MonsterName {
            agent: a,
            name: EncodedText(vec![0x8102, 0x5566]),
        },
        GameMessage::GadgetClass {
            class: 12,
            words: [1, 2],
            byte: 3,
            name: EncodedText(vec![0x8103, 0x0101]),
        },
        GameMessage::GadgetName {
            agent: a,
            name: EncodedText(vec![0x8104, 0x0102]),
        },
        GameMessage::Professions {
            agent: a,
            primary: 3,
            secondary: 7,
        },
        GameMessage::CharProfessions {
            agent: a,
            primary: 5,
            secondary: 7,
            flags: 1,
        },
        GameMessage::ReloadPlayerComposite { agent: a },
        GameMessage::Map(MapMessage::Init {
            words: vec![0x0102_0304, 0x0506_0708, 9],
        }),
        GameMessage::Map(MapMessage::InitStart {
            dims: [64, 128],
            bytes: 26,
        }),
        GameMessage::Map(MapMessage::Update {
            cell: [18, 23],
            radius: 1,
        }),
        GameMessage::Map(MapMessage::Draw {
            player: 3,
            session: 0x0A0B_0C0D,
            knots: vec![0xFFFE_0010, 0x0002_FFF0],
        }),
        GameMessage::Map(MapMessage::Ping {
            knot: 0x0005_FFFB,
            colour: 0xFFFF_0000,
            extra: 7,
        }),
        GameMessage::Map(MapMessage::MissionBits {
            arrays: [vec![1], vec![], vec![2, 3], vec![], vec![0x70, 0x0010_0000]],
        }),
        GameMessage::Map(MapMessage::MarkerAdd {
            id: 4,
            point: crate::game::typed::MapPointBits {
                x_bits: 100.5f32.to_bits(),
                y_bits: (-20.0f32).to_bits(),
                plane: 1,
            },
            colour: 2,
            flags: 1,
            file: 0x0001_2345,
            name: EncodedText(vec![0x0108, 0x0107, 0x0001]),
        }),
        GameMessage::Map(MapMessage::MarkerRemove { id: 4 }),
        GameMessage::Map(MapMessage::MarkerColour { id: 4, colour: 6 }),
        GameMessage::Map(MapMessage::MarkerFile {
            id: 4,
            file: 191_421,
        }),
        GameMessage::Map(MapMessage::FlagHero {
            agent: 0x33,
            point: crate::game::typed::MapPointBits {
                x_bits: 50.0f32.to_bits(),
                y_bits: 60.0f32.to_bits(),
                plane: 0,
            },
        }),
        GameMessage::Map(MapMessage::FlagParty {
            point: crate::game::typed::MapPointBits {
                x_bits: f32::INFINITY.to_bits(),
                y_bits: f32::INFINITY.to_bits(),
                plane: 0,
            },
        }),
        GameMessage::Map(MapMessage::VanquishBits {
            words: vec![0x10, 0x8000_0000],
        }),
        GameMessage::Map(MapMessage::ChallengeCompleted {
            words: vec![0, 0x0040_0000],
        }),
        GameMessage::Map(MapMessage::CaptureFinalize {
            value: 7,
            boundary: 3,
        }),
        GameMessage::Cinematic(CinematicMessage::Abort),
        GameMessage::Cinematic(CinematicMessage::AbortStatus {
            skips: 1,
            members: 4,
        }),
        GameMessage::Cinematic(CinematicMessage::ActivateChain { chain: 1 }),
        GameMessage::Cinematic(CinematicMessage::AlreadyPlaying { flag: 0 }),
        GameMessage::Cinematic(CinematicMessage::LabelCharacter {
            token: 1,
            agent: 0x17,
            name: EncodedText(vec![0x108, 0x107, 0x1]),
        }),
        GameMessage::Cinematic(CinematicMessage::Play),
        GameMessage::Cinematic(CinematicMessage::Script {
            bytes: vec![0, 10, 1, 1, 0, 0, 0, 0xe8, 0x03],
        }),
        GameMessage::Cinematic(CinematicMessage::Terminate),
    ]
}

/// `139` and `140` decode as the documented fields: 64 × 128 cells, 26 bytes;
/// cell `(18, 23)`, radius 1.
#[test]
fn sample_map_messages_decode() {
    let start = [0x8b, 0x00, 0x40, 0, 0, 0, 0x80, 0, 0, 0, 0x1a, 0, 0, 0];
    assert_eq!(
        typed(&start),
        GameMessage::Map(MapMessage::InitStart {
            dims: [64, 128],
            bytes: 26
        })
    );
    // A `148`'s head: four empty arrays, then 27 unlocked words.
    let mut bits = vec![0x94, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0x1b, 0x00];
    bits.extend(std::iter::repeat_n(0u8, 27 * 4));
    bits[12] = 0x70;
    let GameMessage::Map(MapMessage::MissionBits { arrays }) = typed(&bits) else {
        panic!("148 types as MissionBits");
    };
    assert!(arrays[..4].iter().all(Vec::is_empty));
    assert_eq!((arrays[4].len(), arrays[4][0]), (27, 0x70));
    // A `148` with all five arrays filled (values invented): each keeps its
    // wire place.
    let mut full = vec![0x94, 0x00];
    for (n, word) in [(3u16, 0x11u32), (2, 0x22), (4, 0x33), (1, 0x44), (5, 0x55)] {
        full.extend(n.to_le_bytes());
        for _ in 0..n {
            full.extend(word.to_le_bytes());
        }
    }
    let GameMessage::Map(MapMessage::MissionBits { arrays }) = typed(&full) else {
        panic!("148 types as MissionBits");
    };
    let shape: Vec<(usize, u32)> = arrays.iter().map(|a| (a.len(), a[0])).collect();
    assert_eq!(
        shape,
        [(3, 0x11), (2, 0x22), (4, 0x33), (1, 0x44), (5, 0x55)]
    );
    let update = [0x8c, 0x00, 0x12, 0, 0, 0, 0x17, 0, 0, 0, 0x01];
    assert_eq!(
        typed(&update),
        GameMessage::Map(MapMessage::Update {
            cell: [18, 23],
            radius: 1
        })
    );
}

fn opcode_of(message: &GameMessage) -> u16 {
    let wire = message.to_wire().expect("encodes");
    u16::from_le_bytes([wire[0], wire[1]])
}

/// Every typed variant survives typed → wire → decode → typed unchanged,
/// through the table (both directions are table-driven, so a field typed
/// in the wrong slot fails here rather than producing a plausible stream).
#[test]
fn every_typed_message_round_trips_through_the_wire() {
    let samples = samples();
    for sample in &samples {
        let wire = sample.to_wire().expect("encodes");
        assert_eq!(&typed(&wire), sample, "opcode {}", opcode_of(sample));
    }
    let mut covered: Vec<u16> = samples.iter().map(opcode_of).collect();
    covered.sort_unstable();
    // `ALL` ascends.
    let declared: Vec<u16> = typed_opcodes().map(StocOpcode::code).collect();
    assert_eq!(covered, declared, "one sample per typed opcode");
}

/// The fewest bytes a format admits: counts zero, strings empty.
fn shortest(opcode: u16, fields: &[u32]) -> Vec<u8> {
    let mut out = opcode.to_le_bytes().to_vec();
    let mut index = 0;
    while let Some(&raw) = fields.get(index) {
        let d = Descriptor::new(raw);
        match d.kind().expect("the table validates") {
            FieldKind::Dword | FieldKind::Vec1 => out.extend_from_slice(&[0; 4]),
            FieldKind::Vec2 => out.extend_from_slice(&[0; 8]),
            FieldKind::Vec3 => out.extend_from_slice(&[0; 12]),
            FieldKind::Int | FieldKind::Blob => {
                out.extend(std::iter::repeat_n(0u8, d.param() as usize));
            }
            FieldKind::WStr => out.extend_from_slice(&[0, 0]),
            FieldKind::ArrayHeader => {
                out.extend_from_slice(&[0, 0]);
                index = index.saturating_add(1);
            }
            FieldKind::ArrayData => unreachable!("consumed with its header"),
            FieldKind::Repeat => {
                out.push(0);
                break;
            }
        }
        index = index.saturating_add(1);
    }
    out
}

/// Every registered opcode the typed layer does not claim is `Other`, and
/// none of them is an error: the typed layer never turns a decodable stream
/// into a failing one.
#[test]
fn every_untyped_registered_opcode_is_other_and_never_an_error() {
    let mut others = 0;
    for format in RECV_TABLE.iter().filter(|f| f.is_registered()) {
        let wire = shortest(format.opcode, format.fields());
        let got = typed(&wire);
        if typed_opcodes().any(|op| op.code() == format.opcode) {
            assert_ne!(
                got,
                GameMessage::Other {
                    opcode: format.opcode
                }
            );
        } else {
            assert_eq!(
                got,
                GameMessage::Other {
                    opcode: format.opcode
                }
            );
            others += 1;
        }
    }
    assert_eq!(others, UNTYPED.len());
}

/// `32`'s meanings, from bytes laid out by hand in the message's
/// order rather than by [`GameMessage::to_wire`] — the round trip
/// above cannot see a field grid that is wrong the same way in both
/// directions.
#[test]
fn agent_create_reads_the_expected_grid() {
    let mut wire = 32u16.to_le_bytes().to_vec();
    wire.extend_from_slice(&7u32.to_le_bytes()); // agent
    wire.extend_from_slice(&0x2000_0123u32.to_le_bytes()); // model
    wire.push(1); // type (u8 on the wire)
    wire.push(9); // flags
    wire.extend_from_slice(&1000f32.to_le_bytes()); // x
    wire.extend_from_slice(&(-500f32).to_le_bytes()); // y
    wire.extend_from_slice(&5u16.to_le_bytes()); // plane (u16)
    wire.extend_from_slice(&0f32.to_le_bytes()); // direction
    wire.extend_from_slice(&1f32.to_le_bytes());
    wire.push(1); // facing mode
    wire.extend_from_slice(&288f32.to_le_bytes()); // max speed
    wire.extend_from_slice(&1f32.to_le_bytes()); // move speed
    wire.extend_from_slice(&12f32.to_le_bytes()); // radius (0x404)
    for word in [0x11u32, 0x12, 0x13, 0x14, 0x15, 0x16] {
        wire.extend_from_slice(&word.to_le_bytes());
    }
    wire.extend_from_slice(&[0; 8]); // velocity
    wire.extend_from_slice(&f32::INFINITY.to_le_bytes()); // target
    wire.extend_from_slice(&f32::INFINITY.to_le_bytes());
    wire.extend_from_slice(&0x21u16.to_le_bytes()); // target plane
    wire.extend_from_slice(&0x22u32.to_le_bytes()); // move target
    wire.extend_from_slice(&[0; 8]); // segment
    wire.extend_from_slice(&0x23u16.to_le_bytes()); // segment plane
    assert_eq!(wire.len(), 99, "the full wire size");

    let GameMessage::AgentCreate(c) = typed(&wire) else {
        panic!("not a create");
    };
    assert_eq!(c.agent, AgentId(7));
    assert_eq!(c.model, 0x2000_0123);
    assert_eq!((c.agent_type, c.flags, c.plane, c.facing), (1, 9, 5, 1));
    assert_eq!(
        c.position,
        Coord {
            x: 1000.0,
            y: -500.0
        }
    );
    assert_eq!(c.direction, Coord { x: 0.0, y: 1.0 });
    assert_eq!(c.max_speed.to_bits(), 288f32.to_bits());
    assert_eq!(c.radius.to_bits(), 12f32.to_bits());
    assert_eq!(
        (c.team_token, c.team_radius.to_bits()),
        (0x11, 0x12),
        "f11 the token, f12 the radius's bits"
    );
    assert_eq!(
        (
            c.stop_movement,
            c.stop_rotation,
            c.time,
            c.path_around_count
        ),
        (0x13, 0x14, 0x15, 0x16),
        "f13..f16 in order"
    );
    assert!(!c.target.x.is_finite(), "the no-point sentinel");
    assert_eq!(
        (c.target_plane, c.move_target, c.segment_plane),
        (0x21, 0x22, 0x23)
    );
}

/// `41`: `{u32 agent, vec2 destination, u16 plane, u16 current plane}` — 18
/// wire bytes.
#[test]
fn a_move_path_reads_agent_destination_and_plane() {
    let mut wire = 41u16.to_le_bytes().to_vec();
    wire.extend_from_slice(&3u32.to_le_bytes());
    wire.extend_from_slice(&(-120.5f32).to_le_bytes());
    wire.extend_from_slice(&64.0f32.to_le_bytes());
    wire.extend_from_slice(&17u16.to_le_bytes());
    wire.extend_from_slice(&5u16.to_le_bytes());
    assert_eq!(wire.len(), 18);
    assert_eq!(
        typed(&wire),
        GameMessage::AgentMovePath {
            agent: AgentId(3),
            destination: Coord { x: -120.5, y: 64.0 },
            plane: 17,
            current_plane: 5,
        }
    );
}

/// `46`'s two `0x404` slots are floats; `0x40060A92` is 2π/3.
#[test]
fn a_rotation_reads_its_integer_slots_as_floats() {
    let mut wire = 46u16.to_le_bytes().to_vec();
    wire.extend_from_slice(&9u32.to_le_bytes());
    wire.extend_from_slice(&f32::INFINITY.to_le_bytes());
    wire.extend_from_slice(&0x4006_0A92u32.to_le_bytes());
    let GameMessage::AgentRotation { angle, rate, .. } = typed(&wire) else {
        panic!("not a rotation");
    };
    assert!(angle.is_infinite(), "+inf: no target angle");
    assert!((rate - 2.0944).abs() < 1e-4, "{rate}");
}

/// The one personal-data field never reaches a `Debug` string.
#[test]
fn a_player_name_is_not_printed() {
    let name: Vec<u16> = "Secret Name".encode_utf16().collect();
    let message = GameMessage::PlayerClass(PlayerClass {
        player: 0,
        agent: AgentId(1),
        appearance: 0,
        byte_10: 0,
        words_14: [0, 0],
        name: PlayerName(name),
    });
    let text = format!("{message:?}");
    assert!(!text.contains("83"), "no unit value: {text}"); // 'S' = 83
    assert!(text.contains("redacted"), "{text}");
}

/// A redirect's address and its two tokens (`words[0]`, `words[4]`) never
/// reach `Debug`, plain or pretty, bare or inside a `GameMessage` decoded
/// from the wire — decimal and hex. The other four words still print.
#[test]
fn a_redirect_prints_neither_its_address_nor_its_tokens() {
    const WORLD: u32 = 0x5EC7_E701; // 1590159105
    const PLAYER: u32 = 0x7AB0_C0DE; // 2058403038
    let redirect = Redirect {
        address: [0xC0; 24],
        words: [WORLD, 2, 449, 3, PLAYER, 5],
    };
    assert_eq!(
        Redirect::TOKEN_WORDS.map(|i| redirect.words[i]),
        [WORLD, PLAYER]
    );
    assert_eq!(
        [redirect.world_token(), redirect.player_token()],
        [WORLD, PLAYER],
        "the accessors read TOKEN_WORDS"
    );
    assert_eq!(redirect.socket_v4(), None, "family 0xC0C0 is not AF_INET");
    let next = std::net::SocketAddrV4::new(std::net::Ipv4Addr::new(192, 0, 2, 5), 9112);
    let built = Redirect::to_v4(next, WORLD, PLAYER);
    assert_eq!(built.socket_v4(), Some(next));
    assert_eq!(&built.address[..8], &[2, 0, 0x23, 0x98, 192, 0, 2, 5]);
    let message = GameMessage::Redirect(redirect);
    let decoded = typed(&message.to_wire().expect("encodes"));
    assert_eq!(decoded, message);
    let text = format!("{redirect:?} {redirect:#?} {message:?} {message:#?} {decoded:?}");
    for token in [WORLD, PLAYER] {
        for forbidden in [
            token.to_string(),
            format!("{token:x}"),
            format!("{token:X}"),
            format!("{:x}", token.swap_bytes()),
        ] {
            assert!(!text.contains(&forbidden), "{forbidden} in {text}");
        }
    }
    assert!(!text.contains("192"), "address byte in {text}");
    assert!(text.contains("449"), "the map id still prints: {text}");
}

/// No string-bearing typed message prints its text: `86`, `89` and `155`
/// with a marker unit in every slot, and the marker's decimal and hex
/// renderings absent from `Debug`: no runtime text in a log.
#[test]
fn no_typed_message_prints_its_text() {
    const MARK: u16 = 0x7A7A; // 31354
    let marked = vec![MARK; 7];
    let messages = [
        GameMessage::MonsterClass(MonsterClass {
            npc_id: 1,
            words: [0; 5],
            bytes: [0; 2],
            name: EncodedText(marked.clone()),
        }),
        GameMessage::MonsterName {
            agent: AgentId(1),
            name: EncodedText(marked.clone()),
        },
        GameMessage::PlayerClass(PlayerClass {
            player: 0,
            agent: AgentId(1),
            appearance: 0,
            byte_10: 0,
            words_14: [0, 0],
            name: PlayerName(marked.clone()),
        }),
        // Chat: bodies, sender names, guild tags. The tag
        // field is `wstr[6]`, so it carries five marks.
        GameMessage::SystemText(SystemText {
            reason: 0,
            value: 0,
            str1: ChatText(marked.clone()),
            str2: ChatText(marked.clone()),
        }),
        GameMessage::ChatChunk(ChatText(marked.clone())),
        GameMessage::ChatFinalizeAgent {
            agent: AgentId(1),
            channel: CommChannel(0),
            name: SenderName(marked.clone()),
        },
        GameMessage::ChatFinalizeExternal {
            channel: CommChannel(0),
            name: SenderName(marked),
            guild_tag: GuildTag(vec![MARK; 5]),
        },
    ];
    for message in &messages {
        // Through the wire and back, so the decoded form is what is printed.
        let decoded = typed(&message.to_wire().expect("encodes"));
        let text = format!("{decoded:?} {message:?} {decoded:#?}");
        for forbidden in ["31354", "7a7a", "7A7A", "zzz"] {
            assert!(!text.contains(forbidden), "{forbidden} in {text}");
        }
    }
}

/// A field of the wrong kind where the table says otherwise is a
/// `TypedError`, not a panic. Reachable only from a hand-built message.
#[test]
fn a_mis_shaped_message_is_a_typed_error() {
    let message = Message {
        format: &RECV_TABLE[30],
        fields: vec![Field::Text(&[])],
        wire_len: 0,
    };
    assert_eq!(
        GameMessage::from_message(&message),
        Err(TypedError { opcode: 30 })
    );
    // A trailing field the typed layer does not know about is an error too.
    let message = Message {
        format: &RECV_TABLE[33],
        fields: vec![Field::Int(1), Field::Int(2)],
        wire_len: 0,
    };
    assert_eq!(
        GameMessage::from_message(&message),
        Err(TypedError { opcode: 33 })
    );
}

/// `agent()` answers for the per-agent messages and not for the rest.
#[test]
fn per_agent_messages_name_their_agent() {
    assert_eq!(
        GameMessage::AgentMoveAbort { agent: AgentId(4) }.agent(),
        Some(AgentId(4))
    );
    assert_eq!(GameMessage::EnterWorld.agent(), None);
    assert_eq!(GameMessage::PlayerBlank { player_number: 4 }.agent(), None);
}

fn opcode_at(wire: &[u8]) -> u16 {
    u16::from_le_bytes([wire[0], wire[1]])
}

/// Every proper prefix of every sample's wire is "need more bytes"
/// ([`GameDecodeError::Cursor`], the stream driver's retry signal): never a
/// message, never another error, never a panic. The wire has no length
/// prefix, so a cut anywhere reads as short.
#[test]
fn every_proper_prefix_of_a_sample_is_need_more_bytes() {
    for wire in sample_wires() {
        for cut in 0..wire.len() {
            let got = decode(&mut Cursor::new(&wire[..cut])).map(|m| m.opcode());
            assert!(
                matches!(got, Err(GameDecodeError::Cursor(_))),
                "opcode {} cut at {cut} of {}: {got:?}",
                opcode_at(&wire),
                wire.len()
            );
        }
    }
}

/// The samples back to back decode as themselves, each from exactly its own
/// bytes, and a sample followed by junk leaves the junk: no decoder reads
/// into the next message or stops short of its own end (the descriptor list
/// alone fixes a message's extent).
#[test]
fn back_to_back_samples_each_decode_from_exactly_their_own_bytes() {
    let wires = sample_wires();
    let stream = wires.concat();
    let mut cursor = Cursor::new(&stream);
    for wire in &wires {
        let start = cursor.position();
        let message = decode(&mut cursor).expect("decodes");
        assert_eq!(
            cursor.position().saturating_sub(start),
            wire.len(),
            "opcode {}",
            opcode_at(wire)
        );
        assert_eq!(GameMessage::from_message(&message), Ok(typed(wire)));
    }
    assert!(cursor.is_empty());

    for wire in &wires {
        let mut long = wire.clone();
        long.extend_from_slice(&[0xA5; 3]);
        let mut cursor = Cursor::new(&long);
        let message = decode(&mut cursor).expect("decodes");
        assert_eq!(cursor.remaining(), 3, "opcode {}", opcode_at(wire));
        assert_eq!(GameMessage::from_message(&message), Ok(typed(wire)));
    }
}

/// One field at its fewest bytes (as [`shortest`]), except a repeat count of
/// one so that the group's fields are reachable.
fn push_minimal(out: &mut Vec<u8>, d: Descriptor) {
    let param = usize::try_from(d.param()).expect("small");
    match d.kind().expect("the table validates") {
        FieldKind::Dword | FieldKind::Vec1 => out.extend_from_slice(&[0; 4]),
        FieldKind::Vec2 => out.extend_from_slice(&[0; 8]),
        FieldKind::Vec3 => out.extend_from_slice(&[0; 12]),
        FieldKind::Int | FieldKind::Blob => out.extend(std::iter::repeat_n(0u8, param)),
        FieldKind::WStr | FieldKind::ArrayHeader => out.extend_from_slice(&[0, 0]),
        FieldKind::ArrayData => {}
        FieldKind::Repeat => out.push(1),
    }
}

/// Every counted field of every typed row — array, repeat group, string —
/// with a count past its bound and no payload behind it is refused by that
/// bound, at that count's offset: `CountOverReserve`, `RepeatOverMax`,
/// `StringOverBound` (a string's bound is strict, `units < param`). Never
/// `Cursor`: the decoder checks before it reads the payload.
#[test]
fn an_over_bound_count_is_refused_before_its_payload() {
    use GameDecodeError as E;
    let mut checked = 0usize;
    for op in typed_opcodes() {
        let fields = RECV_TABLE[usize::from(op.code())].fields();
        for (i, &raw) in fields.iter().enumerate() {
            let d = Descriptor::new(raw);
            let kind = d.kind().expect("the table validates");
            let bound = d.param();
            let counts: [u32; 2] = match kind {
                FieldKind::ArrayHeader => [bound.saturating_add(1), u32::from(u16::MAX)],
                FieldKind::Repeat => [bound.saturating_add(1), u32::from(u8::MAX)],
                FieldKind::WStr => [bound, u32::from(u16::MAX)],
                _ => continue,
            };
            for count in counts {
                let mut wire = op.code().to_le_bytes().to_vec();
                for &before in &fields[..i] {
                    push_minimal(&mut wire, Descriptor::new(before));
                }
                let at = u32::try_from(wire.len()).expect("small");
                if kind == FieldKind::Repeat {
                    wire.push(u8::try_from(count).expect("a u8 count"));
                } else {
                    let count = u16::try_from(count).expect("a u16 count");
                    wire.extend_from_slice(&count.to_le_bytes());
                }
                let got = decode(&mut Cursor::new(&wire)).map(|m| m.opcode());
                let refused = match kind {
                    FieldKind::ArrayHeader => matches!(got,
                        Err(E::CountOverReserve { at: a, count: c, reserve })
                            if a == at && c == count && reserve == bound),
                    FieldKind::Repeat => matches!(got,
                        Err(E::RepeatOverMax { at: a, count: c, max })
                            if a == at && c == count && max == bound),
                    _ => matches!(got,
                        Err(E::StringOverBound { at: a, units, bound: b })
                            if a == at && units == count && b == bound),
                };
                assert!(
                    refused,
                    "opcode {} field {i} count {count}: {got:?}",
                    op.code()
                );
                checked = checked.saturating_add(1);
            }
        }
    }
    // 80 counted fields in the 248 typed rows, two counts each.
    assert!(checked >= 160, "{checked} checks");
}

/// One field at its most bytes: integers all ones, an array at its reserve,
/// a string one unit under its bound. Returns the descriptors consumed.
fn push_largest(out: &mut Vec<u8>, fields: &[u32]) -> usize {
    let d = Descriptor::new(fields[0]);
    let param = usize::try_from(d.param()).expect("small");
    match d.kind().expect("the table validates") {
        FieldKind::Dword => out.extend_from_slice(&[0xFF; 4]),
        FieldKind::Int => out.extend(std::iter::repeat_n(0xFFu8, param)),
        FieldKind::Vec1 => out.extend_from_slice(&1.5f32.to_le_bytes()),
        FieldKind::Vec2 => out.extend(std::iter::repeat_n(1.5f32.to_le_bytes(), 2).flatten()),
        FieldKind::Vec3 => out.extend(std::iter::repeat_n(1.5f32.to_le_bytes(), 3).flatten()),
        FieldKind::Blob => out.extend(std::iter::repeat_n(0xABu8, param)),
        FieldKind::WStr => {
            let units = param.saturating_sub(1);
            out.extend_from_slice(&u16::try_from(units).expect("u16").to_le_bytes());
            out.extend(std::iter::repeat_n(MARK.to_le_bytes(), units).flatten());
        }
        FieldKind::ArrayHeader => {
            out.extend_from_slice(&u16::try_from(param).expect("u16").to_le_bytes());
            let bytes = param.saturating_mul(usize::try_from(d.element_bytes()).expect("small"));
            out.extend(std::iter::repeat_n(0xFFu8, bytes));
            return 2;
        }
        FieldKind::ArrayData | FieldKind::Repeat => unreachable!("handled by the caller"),
    }
    1
}

/// The most bytes a format admits: [`push_largest`] for every field, and a
/// repeat group at its maximum count.
fn largest(opcode: u16, fields: &[u32]) -> Vec<u8> {
    let mut out = opcode.to_le_bytes().to_vec();
    let walk = |out: &mut Vec<u8>, list: &[u32]| {
        let mut index = 0;
        while index < list.len() {
            index = index.saturating_add(push_largest(out, &list[index..]));
        }
    };
    let repeat = fields
        .iter()
        .position(|&raw| Descriptor::new(raw).kind() == Some(FieldKind::Repeat));
    match repeat {
        None => walk(&mut out, fields),
        Some(at) => {
            walk(&mut out, &fields[..at]);
            let max = Descriptor::new(fields[at]).param();
            out.push(u8::try_from(max).expect("a u8 maximum"));
            for _ in 0..max {
                walk(&mut out, &fields[at.saturating_add(1)..]);
            }
        }
    }
    out
}

/// Every typed opcode's largest valid message — arrays at their reserve, a
/// repeat at its maximum, strings one unit under their bound, every integer
/// all ones — decodes whole and types without error: no typed decoder reads
/// a field narrower than its `table.rs` row or bounds an array tighter than
/// its reserve.
#[test]
fn the_largest_message_of_every_typed_opcode_types() {
    let mut refused = Vec::new();
    for op in typed_opcodes() {
        let wire = largest(op.code(), RECV_TABLE[usize::from(op.code())].fields());
        let mut cursor = Cursor::new(&wire);
        let message = decode(&mut cursor).expect("a valid message decodes");
        assert!(cursor.is_empty(), "opcode {} left bytes", op.code());
        if GameMessage::from_message(&message).is_err() {
            refused.push(op.code());
        }
    }
    assert_eq!(refused, Vec::<u16>::new(), "typed errors on valid input");
}

/// No sample prints its text: every per-module sample's text starts with
/// [`MARK`], and its decimal and hex renderings are absent from the decoded
/// message's `Debug`, plain and pretty (`PlayerName`,
/// `HenchmanName` and `EncodedText` print a length only).
#[test]
fn no_sample_prints_its_text() {
    for wire in sample_wires() {
        let decoded = typed(&wire);
        let text = format!("{decoded:?} {decoded:#?}");
        for forbidden in ["31354", "7a7a", "7A7A", "zzz"] {
            assert!(
                !text.contains(forbidden),
                "opcode {}: {forbidden} in {text}",
                opcode_at(&wire)
            );
        }
    }
}

/// `63 BuffSourceAdd` from bytes laid out by hand in the message's order —
/// **the agent the upkeep is on first, then the maintainer** (`buff.rs`'s
/// module doc). The round trip cannot see a swap made in both directions;
/// `64`'s drop names the maintainer and `65` (same fields) the agent first,
/// source second.
#[test]
fn buff_source_add_reads_the_target_before_the_maintainer() {
    let fields = |opcode: u16| {
        let mut wire = opcode.to_le_bytes().to_vec();
        wire.extend_from_slice(&0x1Bu32.to_le_bytes()); // dword: the hero it is on
        wire.extend_from_slice(&0x19u32.to_le_bytes()); // dword: the caster
        wire.extend_from_slice(&255u16.to_le_bytes()); // u16 skill
        wire.extend_from_slice(&13u32.to_le_bytes()); // u32 int
        wire.extend_from_slice(&0x53u32.to_le_bytes()); // u32 buff id
        wire
    };
    assert_eq!(
        typed(&fields(63)),
        GameMessage::Buff(BuffMessage::SourceAdd {
            agent: AgentId(0x19),
            target: AgentId(0x1B),
            skill: 255,
            value: 13,
            buff_id: 0x53,
        })
    );
    assert_eq!(
        typed(&fields(65)),
        GameMessage::Buff(BuffMessage::TargetAdd {
            agent: AgentId(0x1B),
            source: AgentId(0x19),
            skill: 255,
            level: 13,
            buff_id: 0x53,
        })
    );
    let mut drop = 64u16.to_le_bytes().to_vec();
    drop.extend_from_slice(&0x19u32.to_le_bytes());
    drop.extend_from_slice(&0x53u32.to_le_bytes());
    assert_eq!(
        typed(&drop),
        GameMessage::Buff(BuffMessage::SourceRemove {
            agent: AgentId(0x19),
            buff_id: 0x53,
        })
    );
}

/// `420 Reconnect` from bytes laid out by hand in the message's
/// order: `409`'s six fields, `405`'s five, the `wstr[20]` character
/// name, then `405`'s server-time blob. Its `MapLoad` equals the same values
/// sent as a `405`, and the name is a redacted [`PlayerName`].
#[test]
fn reconnect_reads_map_data_then_load_map_with_the_name_before_the_time() {
    let mut load = 405u16.to_le_bytes().to_vec();
    load.extend_from_slice(&156_827u32.to_le_bytes()); // id
    load.extend_from_slice(&(-1234.5f32).to_le_bytes()); // x
    load.extend_from_slice(&678.25f32.to_le_bytes()); // y
    load.extend_from_slice(&4u16.to_le_bytes()); // plane
    load.push(0x7F); // facing
    load.push(5);
    let time = [8, 7, 6, 5, 4, 3, 2, 1];

    let name = [MARK, 0x62, 0x63];
    let mut wire = 420u16.to_le_bytes().to_vec();
    wire.extend_from_slice(&1u32.to_le_bytes()); // dword
    wire.extend_from_slice(&0xD6u16.to_le_bytes()); // map
    wire.push(9);
    wire.extend_from_slice(&0x0A0B_0C0Du32.to_le_bytes());
    wire.push(10);
    wire.push(11);
    wire.extend_from_slice(&load[2..]); // 405's order
    wire.extend_from_slice(&3u16.to_le_bytes()); // wstr[20]
    for unit in name {
        wire.extend_from_slice(&unit.to_le_bytes());
    }
    wire.extend_from_slice(&time); // blob(8)
    load.extend_from_slice(&time);

    let GameMessage::LoadMap(expected) = typed(&load) else {
        panic!("405 types as LoadMap");
    };
    let got = typed(&wire);
    assert_eq!(
        got,
        GameMessage::Reconnect {
            agent: AgentId(1),
            map_id: 0xD6,
            bytes: [9, 10, 11],
            word_10: 0x0A0B_0C0D,
            load: expected,
            name: PlayerName(name.to_vec()),
        }
    );
    let text = format!("{got:?}");
    assert!(text.contains("redacted"), "{text}");
    assert!(!text.contains("31354"), "no name unit in {text}");
}

/// `116 HeroDataAddMercenary` from bytes laid out by hand in
/// the message's order: hero, level, two professions, two words, a byte, the
/// flag, the id, two runs of five words, the `wstr[32]` name — no skills. The
/// name is a character name, redacted.
#[test]
fn hero_mercenary_reads_two_five_word_arrays_then_the_name() {
    let mut wire = 116u16.to_le_bytes().to_vec();
    wire.extend_from_slice(&0x0123u16.to_le_bytes()); // hero
    wire.extend_from_slice(&[20, 6, 3]); // level, primary, secondary
    wire.extend_from_slice(&0x14u32.to_le_bytes());
    wire.extend_from_slice(&0x18u32.to_le_bytes());
    wire.extend_from_slice(&[0x1C, 0x20]); // the flag
    wire.extend_from_slice(&0x24u32.to_le_bytes()); // id
    for word in [
        0x28u32, 0x2C, 0x30, 0x34, 0x38, 0x3C, 0x40, 0x44, 0x48, 0x4C,
    ] {
        wire.extend_from_slice(&word.to_le_bytes());
    }
    wire.extend_from_slice(&2u16.to_le_bytes());
    wire.extend_from_slice(&MARK.to_le_bytes());
    wire.extend_from_slice(&0x0062u16.to_le_bytes());

    let GameMessage::Item(ItemMessage::HeroData(HeroData {
        hero,
        level,
        primary,
        secondary,
        word_14,
        word_18,
        skills,
        byte_1c,
        flag,
        mercenary: Some(m),
    })) = typed(&wire)
    else {
        panic!("116 types as a mercenary hero row");
    };
    assert_eq!(
        (hero, level, primary, secondary, word_14, word_18),
        (0x0123, 20, 6, 3, 0x14, 0x18)
    );
    assert_eq!(skills, []);
    assert_eq!((byte_1c, flag, m.id), (0x1C, 0x20, 0x24));
    assert_eq!(m.a, [0x28, 0x2C, 0x30, 0x34, 0x38], "the first five words");
    assert_eq!(m.b, [0x3C, 0x40, 0x44, 0x48, 0x4C], "the next five words");
    assert_eq!(m.name, PlayerName(vec![MARK, 0x62]));
    let text = format!("{m:?}");
    assert!(
        !text.contains("31354") && text.contains("redacted"),
        "{text}"
    );
}

/// An item's name (`352`/`353`/`354`, `ItemDetailHigh.name`) and a compass
/// marker's (`141`, `MapMessage::MarkerAdd.name`) are server coded strings:
/// `Debug` prints their length only.
#[test]
fn item_and_marker_names_are_not_printed() {
    let mut high = super::item::tests::high(0x501);
    high.name = vec![MARK; 7];
    let messages = [
        GameMessage::Item(ItemMessage::DetailHigh {
            item: 1,
            high: high.clone(),
        }),
        GameMessage::Item(ItemMessage::DetailAll(super::item::tests::low(2), high)),
        GameMessage::Map(MapMessage::MarkerAdd {
            id: 4,
            point: crate::game::typed::MapPointBits {
                x_bits: 0,
                y_bits: 0,
                plane: 0,
            },
            colour: 2,
            flags: 1,
            file: 3,
            name: EncodedText(vec![MARK; 7]),
        }),
    ];
    for message in &messages {
        let decoded = typed(&message.to_wire().expect("encodes"));
        let text = format!("{decoded:?}");
        assert!(!text.contains("31354"), "{text}");
    }
}

/// `351 ReportDetailLowReset` and `354 ReportDetailAllReset` are their own
/// messages (`opcode.rs`): `350`'s and `353`'s bytes relabelled `351` / `354`
/// type as their own variants and re-encode under their own opcode.
#[test]
fn the_detail_reset_messages_keep_their_opcode() {
    for (reset, wire) in reset_wires() {
        let message = typed(&wire);
        assert!(
            matches!(
                message,
                GameMessage::Item(ItemMessage::DetailLowReset(_) | ItemMessage::DetailAllReset(..))
            ),
            "{message:?}"
        );
        assert_eq!(
            opcode_at(&message.to_wire().expect("encodes")),
            reset,
            "{message:?}"
        );
    }
}
