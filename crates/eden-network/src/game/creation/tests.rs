//! Codec tests for [`super`] and transcript tests for the creation phases of
//! [`crate::game::session::GameSession`].
//!
//! Every fixture is synthetic, built from the documented layout. Names are
//! invented.

use eden_core::Cursor;

use super::{
    CHARACTER_SUMMARY_MAX, CTOS_ACK_CREATION_DATA_BEGIN, CTOS_ACK_CREATION_DATA_END,
    CTOS_CREATE_CHARACTER, CTOS_ITEM_SET_COLOR, CTOS_SET_PROFESSION, CreateCharacter, CreateFlags,
    CreationDecodeError, CreationMessage, CreationName, CreationNameError, CreationRejected,
    NAME_MAX_UNITS, ProfessionPreview, STOC_CREATION_COMPLETE, STOC_CREATION_DATA_BEGIN,
    STOC_CREATION_DATA_END, STOC_CREATION_ERROR, creation_opcodes, encode_ack_creation_data_begin,
    encode_ack_creation_data_end,
};
use crate::game::connect::GameConnectHeader;
use crate::game::decode::{Field, decode};
use crate::game::encode::{PROVENANCE_MASK, encode};
use crate::game::error::GameDecodeError;
use crate::game::session::{
    Action, Event, GameSession, GameSessionConfig, GameSessionError, Phase,
};
use crate::game::table::RECV_TABLE;

// --- Synthetic builders -----------------------------------------------------

/// An invented eight-letter name.
const NAME8: &str = "Aldo Fen";

fn opcode_of(bytes: &[u8]) -> u16 {
    u16::from_le_bytes([bytes[0], bytes[1]])
}

fn utf16le(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// `392` through the real encoder and `RECV_TABLE`'s own row, so the fixture
/// follows the table rather than a hand layout.
fn complete(guid: [u8; 16], name: &str, map_id: u16, summary: &[u8]) -> Vec<u8> {
    let name = utf16le(name);
    let mut out = Vec::new();
    encode(
        &mut out,
        STOC_CREATION_COMPLETE,
        RECV_TABLE[usize::from(STOC_CREATION_COMPLETE)].fields(),
        &[
            Field::Blob(&guid),
            Field::Text(&name),
            Field::Int(u32::from(map_id)),
            Field::Array {
                elements: summary,
                element_bytes: 1,
                reserve: 1024,
            },
        ],
        false,
    )
    .expect("a well-formed 392");
    out
}

fn rejected(code: u32) -> Vec<u8> {
    let mut out = STOC_CREATION_ERROR.to_le_bytes().to_vec();
    out.extend_from_slice(&code.to_le_bytes());
    out
}

fn bare(opcode: u16) -> Vec<u8> {
    opcode.to_le_bytes().to_vec()
}

/// `380 ChapterMask`: four one-byte ints.
fn chapter_mask() -> Vec<u8> {
    let mut out = bare(380);
    out.extend_from_slice(&[0x1f, 0x1f, 0, 0]);
    out
}

fn summary(len: u8) -> Vec<u8> {
    (0..len).collect()
}

fn create_request(name: &str, appearance: u32, flags: CreateFlags) -> CreateCharacter {
    CreateCharacter {
        name: CreationName::new(name).expect("a valid name"),
        appearance,
        flags,
    }
}

// --- Codec: opcodes ---------------------------------------------------------

/// A transposed constant would sequence the wrong message; the right-hand
/// names come from the generated table, not from this module.
/// The create request is encoded with the client's send format:
/// `wstr[20]` (`0x1417`), the appearance pair as `blob(8)` (`0x805`), flags
/// (`0x404`) — and walks back to exactly those three fields.
#[test]
fn the_create_request_uses_the_client_send_format() {
    use crate::game::ctos::send_format;
    use crate::game::decode::walk;

    let client = send_format(CTOS_CREATE_CHARACTER).expect("a send format");
    assert_eq!(super::FIELDS_CREATE_CHARACTER, client);
    let wire = create_request(NAME8, 0x1234_5678, CreateFlags::ALL)
        .encode(false)
        .expect("encodes");
    let fields = walk(&mut Cursor::new(&wire[2..]), client).expect("walks");
    let mut pair = 0x1234_5678u32.to_le_bytes().to_vec();
    pair.extend_from_slice(&0u32.to_le_bytes());
    assert!(
        matches!(fields.as_slice(), [Field::Text(_), Field::Blob(b), Field::Int(7)] if *b == pair.as_slice())
    );
}

#[test]
fn creation_opcodes_match_their_rows_names() {
    for (opcode, name) in creation_opcodes() {
        let row = &RECV_TABLE[usize::from(opcode)];
        assert_eq!(row.name(), name, "opcode {opcode}");
        assert!(row.is_decodable(), "opcode {opcode}");
    }
}

// --- Codec: CtoS ------------------------------------------------------------

#[test]
fn the_two_acks_are_the_opcode_word_alone() {
    assert_eq!(
        encode_ack_creation_data_begin(true),
        (CTOS_ACK_CREATION_DATA_BEGIN | PROVENANCE_MASK).to_le_bytes()
    );
    assert_eq!(
        encode_ack_creation_data_end(true),
        (CTOS_ACK_CREATION_DATA_END | PROVENANCE_MASK).to_le_bytes()
    );
    // Byte pins: CtoS 137 / 138.
    assert_eq!(encode_ack_creation_data_begin(false), [0x89, 0x00]);
    assert_eq!(encode_ack_creation_data_end(false), [0x8A, 0x00]);
}

/// `96` then seven `132`, four bytes each, the dyes in `4, 2, 3, 6, 5, 0, 1`
/// order, each carrying its own slot's colour.
#[test]
fn the_preview_is_one_profession_then_seven_dyes_in_the_clients_order() {
    // Colour = 10 + slot, so a dye sent for the wrong slot is visible.
    let colors = [10, 11, 12, 13, 14, 15, 16];
    let preview = ProfessionPreview::new(2, 7, colors).expect("Assassin is a profession");
    let sends = preview.encode(false).expect("encode");
    assert_eq!(sends.len(), 8);
    assert_eq!(sends[0], [CTOS_SET_PROFESSION.to_le_bytes()[0], 0, 2, 7]);
    // Written out rather than read from `PREVIEW_SLOT_ORDER`: the order is the
    // claim.
    for (send, slot) in sends[1..].iter().zip([4, 2, 3, 6, 5, 0, 1]) {
        assert_eq!(send.len(), 4);
        assert_eq!(opcode_of(send), CTOS_ITEM_SET_COLOR);
        assert_eq!(send[2], slot);
        assert_eq!(send[3], 10 + slot);
    }
    let with_bit = preview.encode(true).expect("encode");
    assert!(with_bit.iter().all(|m| opcode_of(m) & PROVENANCE_MASK != 0));
}

#[test]
fn a_profession_past_the_eleventh_is_refused() {
    assert!(ProfessionPreview::new(0, 10, [0; 7]).is_some());
    assert!(ProfessionPreview::new(0, 11, [0; 7]).is_none());
    assert!(ProfessionPreview::new(0, 255, [0; 7]).is_none());
}

/// `16 + 2·len`: 32 bytes for 8 characters, 30 for 7.
#[test]
fn create_character_is_sixteen_bytes_plus_the_name() {
    for (name, size) in [(NAME8, 32), ("Bo Tarn", 30)] {
        let bytes = create_request(name, 0, CreateFlags::NONE)
            .encode(true)
            .expect("encode");
        assert_eq!(bytes.len(), size, "{name}");
    }
}

/// Every field at its offset: `u16 len, name, appearance, 0, flags`.
#[test]
fn create_character_lays_out_name_appearance_zero_flags() {
    let appearance = 0xA5C3_1E77;
    let bytes = create_request(NAME8, appearance, CreateFlags::ALL)
        .encode(true)
        .expect("encode");
    assert_eq!(opcode_of(&bytes), CTOS_CREATE_CHARACTER | PROVENANCE_MASK);
    assert_eq!(&bytes[2..4], &8u16.to_le_bytes());
    assert_eq!(&bytes[4..20], utf16le(NAME8).as_slice());
    assert_eq!(&bytes[20..24], &appearance.to_le_bytes());
    assert_eq!(&bytes[24..28], &[0; 4], "appearance_hi is always zero");
    assert_eq!(&bytes[28..32], &7u32.to_le_bytes());
}

/// The three boxes are three distinct bits, mapped as the client maps them
/// by string id.
#[test]
fn the_beta_boxes_map_to_their_bits() {
    assert_eq!(CreateFlags::REFORGED_MODE.bits(), 0x1);
    assert_eq!(CreateFlags::DHUUMS_COVENANT.bits(), 0x2);
    assert_eq!(CreateFlags::MELANDRUS_ACCORD.bits(), 0x4);
    let all = CreateFlags::REFORGED_MODE
        .union(CreateFlags::DHUUMS_COVENANT)
        .union(CreateFlags::MELANDRUS_ACCORD);
    assert_eq!(all, CreateFlags::ALL);
    assert!(all.contains(CreateFlags::DHUUMS_COVENANT));
    assert!(!CreateFlags::NONE.contains(CreateFlags::REFORGED_MODE));
    assert_eq!(CreateFlags::from_bits(7), Some(CreateFlags::ALL));
    assert_eq!(CreateFlags::from_bits(8), None);
    assert_eq!(CreateFlags::from_bits(0x8000_0001), None);
}

/// The wire bound is 19 units; the encoder's own check would refuse 20.
#[test]
fn a_name_is_one_to_nineteen_units_with_no_nul() {
    let nineteen = "A".repeat(NAME_MAX_UNITS);
    assert_eq!(CreationName::new(&nineteen).unwrap().len_units(), 19);
    assert_eq!(
        CreationName::new(&"A".repeat(20)),
        Err(CreationNameError::TooLong { units: 20 })
    );
    assert_eq!(CreationName::new(""), Err(CreationNameError::Empty));
    assert_eq!(CreationName::new("Ab\0c"), Err(CreationNameError::Nul));
    // A character outside the BMP is two units, so the bound is on units.
    let astral = format!("{}\u{1F600}", "A".repeat(18));
    assert_eq!(
        CreationName::new(&astral),
        Err(CreationNameError::TooLong { units: 20 })
    );
}

#[test]
fn a_name_never_prints() {
    let name = CreationName::new(NAME8).unwrap();
    let shown = format!("{name:?} {:?}", create_request(NAME8, 0, CreateFlags::NONE));
    assert!(!shown.contains("Aldo"), "{shown}");
}

// --- Codec: StoC ------------------------------------------------------------

/// One whole message off the wire, typed as the session types it.
fn typed(wire: &[u8]) -> Result<Option<CreationMessage>, CreationDecodeError> {
    let mut cursor = Cursor::new(wire);
    let message = decode(&mut cursor).expect("a whole message");
    assert_eq!(cursor.remaining(), 0);
    CreationMessage::from_message(&message)
}

/// 102 bytes for an 8-character name and a 62-byte summary, reached from the
/// table row alone.
#[test]
fn a_creation_complete_decodes_to_its_four_fields() {
    let guid = [0x5A; 16];
    let wire = complete(guid, NAME8, 248, &summary(62));
    assert_eq!(wire.len(), 102);

    let Some(CreationMessage::Complete(created)) = typed(&wire).unwrap() else {
        panic!("not a completion");
    };
    assert_eq!(created.map_id(), 248);
    assert_eq!(created.guid_on_wire(), &guid);
    assert_eq!(
        created.name_units_on_wire(),
        NAME8.encode_utf16().collect::<Vec<_>>()
    );
    assert_eq!(created.summary_on_wire(), summary(62).as_slice());
    let shown = format!("{created:?}");
    assert!(!shown.contains("Aldo") && !shown.contains("90"), "{shown}");
}

#[test]
fn the_other_three_decode() {
    for (wire, expected) in [
        (bare(STOC_CREATION_DATA_BEGIN), CreationMessage::DataBegin),
        (bare(STOC_CREATION_DATA_END), CreationMessage::DataEnd),
        (
            rejected(29),
            CreationMessage::Rejected(CreationRejected { code: 29 }),
        ),
    ] {
        assert_eq!(typed(&wire).unwrap(), Some(expected));
    }
    assert_eq!(rejected(29).len(), 6, "the expected size");
}

/// Every proper prefix of every message is "need more bytes", never a
/// message and never a different error.
#[test]
fn every_truncation_is_need_more_bytes() {
    for wire in [
        complete([1; 16], NAME8, 7, &summary(62)),
        rejected(29),
        bare(STOC_CREATION_DATA_BEGIN),
    ] {
        for cut in 0..wire.len() {
            let mut cursor = Cursor::new(&wire[..cut]);
            assert!(
                matches!(decode(&mut cursor), Err(GameDecodeError::Cursor(_))),
                "cut {cut} of {}",
                wire.len()
            );
        }
    }
}

/// The client requires a summary of at most 64 bytes; the wire reserve is 1,024.
#[test]
fn a_summary_over_sixty_four_bytes_is_refused() {
    let at_bound = complete([0; 16], "Ok", 1, &[0; CHARACTER_SUMMARY_MAX]);
    assert!(typed(&at_bound).is_ok());
    let over = complete([0; 16], "Ok", 1, &[0; CHARACTER_SUMMARY_MAX + 1]);
    assert_eq!(
        typed(&over),
        Err(CreationDecodeError::SummaryOverBound { bytes: 65 })
    );
}

/// A 20-unit name breaks `392`'s `wstr[20]` bound before any other field.
#[test]
fn a_name_at_the_string_bound_is_refused_by_the_walker() {
    let mut wire = bare(STOC_CREATION_COMPLETE);
    wire.extend_from_slice(&[0; 16]);
    wire.extend_from_slice(&20u16.to_le_bytes());
    wire.extend_from_slice(&[0x41; 40]);
    wire.extend_from_slice(&[0; 4]);
    assert!(matches!(
        decode(&mut Cursor::new(&wire)),
        Err(GameDecodeError::StringOverBound { units: 20, .. })
    ));
}

#[test]
fn any_other_opcode_is_none() {
    assert_eq!(typed(&bare(390)), Ok(None));
}

/// `from_message` on a message whose fields are not the row's shape. The
/// walker cannot produce one, so this builds the `Message` by hand.
#[test]
fn a_wrong_field_shape_is_refused_not_misread() {
    let wire = rejected(29);
    let mut message = decode(&mut Cursor::new(&wire)).unwrap();
    message.fields.push(Field::Int(1));
    assert_eq!(
        CreationMessage::from_message(&message),
        Err(CreationDecodeError::FieldShape {
            opcode: STOC_CREATION_ERROR
        })
    );
}

// --- Session: synthetic transcripts -----------------------------------------

fn session() -> GameSession {
    let mut session = GameSession::new(GameSessionConfig::new(
        GameConnectHeader {
            build_id: crate::game::build::BUILD_38888,
            world_id: 3,
            map_id: 0,
            player_hash: 0x1234_5678,
            account_uuid: [0xA1; 16],
            character_uuid: [0; 16],
            unknown0: 0,
            unknown1: 0,
        },
        vec![0xAB; 64],
    ))
    .expect("a known build");
    session.handle(Event::Connected).unwrap();
    let mut key = vec![0x00, 0x16];
    key.extend_from_slice(&[0x77; 20]);
    session.handle(Event::Received(&key)).unwrap();
    assert_eq!(session.phase(), Phase::InstanceHead);
    session
}

fn sends(actions: &[Action]) -> Vec<Vec<u8>> {
    actions
        .iter()
        .map(|a| match a {
            Action::Send(b) => b.clone(),
            other => panic!("unexpected action {other:?}"),
        })
        .collect()
}

fn feed(session: &mut GameSession, wire: &[u8]) -> Vec<Vec<u8>> {
    sends(&session.handle(Event::Received(wire)).unwrap())
}

/// The server's half up to the create screen: `380`, `393`, `390`, an
/// unlock-stream stand-in, `394`.
fn server_until_ready() -> [Vec<u8>; 5] {
    [
        chapter_mask(),
        bare(STOC_CREATION_DATA_BEGIN),
        bare(390),
        chapter_mask(),
        bare(STOC_CREATION_DATA_END),
    ]
}

fn ready() -> GameSession {
    let mut s = session();
    for message in server_until_ready() {
        feed(&mut s, &message);
    }
    assert_eq!(s.phase(), Phase::CreationReady);
    s
}

fn preview(chapter: u8, profession: u8) -> ProfessionPreview {
    ProfessionPreview::new(chapter, profession, [3; 7]).unwrap()
}

/// The `PvP` shape end to end: ack, ack, three previews (entry, campaign,
/// class), create, success.
#[test]
fn a_pvp_create_runs_from_the_data_stream_to_creation_complete() {
    let mut s = session();
    let mut out: Vec<Vec<u8>> = Vec::new();
    for message in server_until_ready() {
        out.extend(feed(&mut s, &message));
    }
    assert_eq!(s.phase(), Phase::CreationReady);
    for (chapter, profession) in [(0, 1), (0, 1), (0, 2)] {
        out.extend(sends(
            &s.preview_profession(&preview(chapter, profession)).unwrap(),
        ));
    }
    out.extend(sends(
        &s.create_character(&create_request(NAME8, 0x0020_0000, CreateFlags::NONE))
            .unwrap(),
    ));
    assert_eq!(s.phase(), Phase::CreationSubmitted);
    assert_eq!(
        feed(&mut s, &complete([9; 16], NAME8, 248, &summary(62))),
        <[std::vec::Vec<u8>; 0]>::default()
    );

    let opcodes: Vec<u16> = out
        .iter()
        .map(|m| opcode_of(m) & !PROVENANCE_MASK)
        .collect();
    let preview_burst = [96, 132, 132, 132, 132, 132, 132, 132];
    let mut expected = vec![137, 138];
    for _ in 0..3 {
        expected.extend(preview_burst);
    }
    expected.push(139);
    assert_eq!(opcodes, expected);
    assert_eq!(s.phase(), Phase::CharacterCreated);
    let created = s.created_character().expect("392 was kept");
    assert_eq!(created.map_id(), 248);
    assert_eq!(
        created.name_units_on_wire(),
        NAME8.encode_utf16().collect::<Vec<_>>()
    );
    assert_eq!(s.creation_rejection(), None);
}

/// The role-play shape: a rejection returns to the screen, the second create is
/// accepted and succeeds.
#[test]
fn a_rejection_returns_to_the_screen_and_a_second_create_succeeds() {
    let mut s = ready();
    s.create_character(&create_request("Bo Tarn", 1, CreateFlags::ALL))
        .unwrap();
    assert_eq!(
        feed(&mut s, &rejected(29)),
        <[std::vec::Vec<u8>; 0]>::default()
    );
    assert_eq!(s.phase(), Phase::CreationReady);
    assert_eq!(s.creation_rejection(), Some(CreationRejected { code: 29 }));
    assert!(s.created_character().is_none());

    // The screen stays usable: a preview, then the re-send.
    assert_eq!(s.preview_profession(&preview(1, 6)).unwrap().len(), 8);
    let resend = sends(
        &s.create_character(&create_request(NAME8, 1, CreateFlags::ALL))
            .unwrap(),
    );
    assert_eq!(resend.len(), 1);
    assert_eq!(s.creation_rejection(), None, "cleared by the new attempt");
    feed(&mut s, &complete([2; 16], NAME8, 148, &summary(57)));
    assert_eq!(s.phase(), Phase::CharacterCreated);
}

/// The client disables the screen while a create is outstanding, and no
/// screen exists before `394`.
#[test]
fn screen_calls_are_refused_outside_the_ready_phase_and_change_nothing() {
    let mut s = session();
    feed(&mut s, &bare(STOC_CREATION_DATA_BEGIN));
    assert_eq!(s.phase(), Phase::CreationData);
    assert!(matches!(
        s.preview_profession(&preview(0, 1)),
        Err(GameSessionError::OutOfOrder { .. })
    ));
    assert!(matches!(
        s.create_character(&create_request(NAME8, 0, CreateFlags::NONE)),
        Err(GameSessionError::OutOfOrder { .. })
    ));
    assert_eq!(s.phase(), Phase::CreationData);

    let mut s = ready();
    s.create_character(&create_request(NAME8, 0, CreateFlags::NONE))
        .unwrap();
    assert!(matches!(
        s.create_character(&create_request(NAME8, 0, CreateFlags::NONE)),
        Err(GameSessionError::OutOfOrder { .. })
    ));
    assert!(matches!(
        s.preview_profession(&preview(0, 1)),
        Err(GameSessionError::OutOfOrder { .. })
    ));
    assert_eq!(s.phase(), Phase::CreationSubmitted);
}

/// A marker in the wrong phase is counted, never acted on — the same rule
/// the instance load follows.
#[test]
fn creation_markers_out_of_phase_are_counted_not_acted_on() {
    // 394 before 393, and 392/395 with no create outstanding.
    let mut s = session();
    for wire in [
        bare(STOC_CREATION_DATA_END),
        complete([0; 16], NAME8, 1, &[]),
        rejected(29),
    ] {
        assert_eq!(feed(&mut s, &wire), <[std::vec::Vec<u8>; 0]>::default());
    }
    assert_eq!(s.phase(), Phase::InstanceHead);
    assert_eq!(s.unhandled(), 3);
    assert!(s.created_character().is_none());

    // A second 393 once the stream is open does not re-ack.
    feed(&mut s, &bare(STOC_CREATION_DATA_BEGIN));
    assert_eq!(
        feed(&mut s, &bare(STOC_CREATION_DATA_BEGIN)),
        <[std::vec::Vec<u8>; 0]>::default()
    );
    assert_eq!(s.phase(), Phase::CreationData);

    // 392 before the create in the ready phase is ignored too.
    let mut s = ready();
    assert_eq!(
        feed(&mut s, &complete([0; 16], NAME8, 1, &[])),
        <[std::vec::Vec<u8>; 0]>::default()
    );
    assert_eq!(s.phase(), Phase::CreationReady);
    assert!(s.created_character().is_none());
}

/// A map instance never enters the creation phases: `393` after `409` is
/// not an instance head.
#[test]
fn a_map_instance_ignores_creation_data() {
    let mut s = session();
    for wire in [chapter_mask(), bare(390)] {
        feed(&mut s, &wire);
    }
    let mut character = bare(381);
    character.extend_from_slice(&0u16.to_le_bytes());
    feed(&mut s, &character);
    let mut map_data = bare(409);
    // The span counts the opcode word, which `bare` already wrote.
    let min = crate::game::descriptor::wire_span(RECV_TABLE[409].fields())
        .unwrap()
        .min;
    map_data.extend_from_slice(&vec![0; usize::try_from(min - 2).unwrap()]);
    assert_eq!(feed(&mut s, &map_data).len(), 1, "CtoS 145");
    assert_eq!(s.phase(), Phase::ItemStream);
    assert_eq!(
        feed(&mut s, &bare(STOC_CREATION_DATA_BEGIN)),
        <[std::vec::Vec<u8>; 0]>::default()
    );
    assert_eq!(s.phase(), Phase::ItemStream);
}

/// The whole server transcript one byte at a time gives the same sends as
/// message by message: the creation arms sit behind the same reassembly.
#[test]
fn the_transcript_survives_one_byte_delivery() {
    let mut whole = session();
    let mut split = session();
    let wire: Vec<u8> = server_until_ready().concat();
    let whole_out = feed(&mut whole, &wire);
    let mut split_out = Vec::new();
    for byte in &wire {
        split_out.extend(feed(&mut split, std::slice::from_ref(byte)));
    }
    assert_eq!(whole_out, split_out);
    assert_eq!(split.phase(), Phase::CreationReady);

    split
        .create_character(&create_request(NAME8, 0, CreateFlags::NONE))
        .unwrap();
    for byte in complete([4; 16], NAME8, 248, &summary(62)) {
        assert_eq!(
            feed(&mut split, &[byte]),
            <[std::vec::Vec<u8>; 0]>::default()
        );
    }
    assert_eq!(split.phase(), Phase::CharacterCreated);
}

/// An over-bound summary is a protocol fault and stops the link, as every
/// decode fault does.
#[test]
fn an_oversized_summary_stops_the_session() {
    let mut s = ready();
    s.create_character(&create_request(NAME8, 0, CreateFlags::NONE))
        .unwrap();
    let wire = complete([0; 16], NAME8, 1, &[0; CHARACTER_SUMMARY_MAX + 1]);
    assert!(matches!(
        s.handle(Event::Received(&wire)),
        Err(GameSessionError::Creation(
            CreationDecodeError::SummaryOverBound { bytes: 65 }
        ))
    ));
    assert_eq!(s.phase(), Phase::Stopped);
}

/// `reset_instance` forgets the created character with the rest of the
/// instance.
#[test]
fn reset_instance_clears_the_creation_result() {
    let mut s = ready();
    s.create_character(&create_request(NAME8, 0, CreateFlags::NONE))
        .unwrap();
    feed(&mut s, &complete([0; 16], NAME8, 1, &summary(4)));
    assert!(s.created_character().is_some());
    s.reset_instance();
    assert!(s.created_character().is_none());
    assert_eq!(s.phase(), Phase::InstanceHead);
}
