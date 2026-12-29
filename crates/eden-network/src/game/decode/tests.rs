use super::{Field, decode, decode_in, walk};
use crate::game::error::GameDecodeError;
use crate::game::table::{Format, RECV_TABLE, unlisted};
use eden_core::Cursor;

/// Builds agent-block opcode 32, the agent creation, on the wire, from the
/// descriptor list alone. Synthetic.
fn agent_create() -> Vec<u8> {
    let mut out = 32u16.to_le_bytes().to_vec();
    out.extend_from_slice(&0x1234_5678u32.to_le_bytes()); // agent id
    out.extend_from_slice(&0x2000_0001u32.to_le_bytes()); // model id
    out.push(1); // agent type -- ONE wire byte
    out.push(0); // living-kind flag
    out.extend_from_slice(&1000f32.to_le_bytes()); // position x
    out.extend_from_slice(&(-2000f32).to_le_bytes()); // position y
    out.extend_from_slice(&5u16.to_le_bytes()); // z plane -- TWO wire bytes
    out.extend_from_slice(&1f32.to_le_bytes()); // facing x
    out.extend_from_slice(&0f32.to_le_bytes()); // facing y
    out.push(1); // const 1
    out.extend_from_slice(&288f32.to_le_bytes()); // base speed
    out.extend_from_slice(&1f32.to_le_bytes()); // speed modifier
    for _ in 0..7 {
        out.extend_from_slice(&0u32.to_le_bytes());
    }
    out.extend_from_slice(&0f32.to_le_bytes());
    out.extend_from_slice(&0f32.to_le_bytes());
    out.extend_from_slice(&f32::INFINITY.to_le_bytes());
    out.extend_from_slice(&f32::INFINITY.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0f32.to_le_bytes());
    out.extend_from_slice(&0f32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// Opcode 32 is 99 bytes on the wire.
#[test]
fn agent_create_decodes_and_is_99_bytes_on_the_wire() {
    let bytes = agent_create();
    assert_eq!(bytes.len(), 99);
    let mut cursor = Cursor::new(&bytes);
    let message = decode(&mut cursor).expect("opcode 32 must decode");
    assert_eq!(message.opcode(), 32);
    assert_eq!(message.format.name(), "Create");
    assert!(cursor.is_empty(), "the walk consumed exactly the message");

    // A narrow int is narrow on the wire and wide in the slot.
    assert_eq!(message.fields[2], Field::Int(1));
    assert_eq!(message.fields[5], Field::Int(5));
    // 23 descriptors, 23 fields: no arrays and no repeat group here.
    assert_eq!(message.fields.len(), 23);
}

/// `ManifestChunk` (406) is the map asset manifest's payload
/// carrier.
#[test]
fn an_array_carries_count_elements_against_a_larger_reserve() {
    let payload: Vec<u8> = (0..300u32)
        .map(|i| u8::try_from(i % 251).expect("under 256"))
        .collect();
    let mut wire = 406u16.to_le_bytes().to_vec();
    wire.extend_from_slice(&300u16.to_le_bytes());
    wire.extend_from_slice(&payload);

    let mut cursor = Cursor::new(&wire);
    let message = decode(&mut cursor).expect("406 must decode");
    assert!(cursor.is_empty());
    match message.fields.as_slice() {
        [
            Field::Array {
                elements,
                element_bytes,
                reserve,
            },
        ] => {
            assert_eq!(*elements, payload.as_slice());
            assert_eq!(*element_bytes, 1);
            assert_eq!(*reserve, 1024, "the destination reserve, not the count");
        }
        other => panic!("unexpected fields {other:?}"),
    }
}

/// The only bound between a hostile server and a destination buffer, so it
/// must be a `Result`.
///
/// Headquarter enforces the same condition with `assert()`, which compiles
/// out of a release build, and its `unpack` then overflows. The client
/// checks it gracefully, before copying a byte -- and so does this: the
/// buffer below carries **no payload at all**, so a decoder that read
/// first and checked second would fail with a truncation instead.
#[test]
fn an_over_long_array_count_is_refused_before_any_payload_is_read() {
    let mut wire = 406u16.to_le_bytes().to_vec();
    wire.extend_from_slice(&1025u16.to_le_bytes());
    let err = decode(&mut Cursor::new(&wire)).expect_err("1025 > 1024");
    assert!(
        matches!(
            err,
            GameDecodeError::CountOverReserve {
                count: 1025,
                reserve: 1024,
                ..
            }
        ),
        "got {err:?}"
    );
}

/// A string's bound is strictly `units < param`. Headquarter uses `<=` and
/// clamps; a server sending `units == param` would be silently truncated
/// there and disconnected by the client.
#[test]
fn a_string_of_exactly_its_bound_is_refused() {
    // 412 `NotifyDialog` is `{wstr[122]}`.
    let mut wire = 412u16.to_le_bytes().to_vec();
    wire.extend_from_slice(&122u16.to_le_bytes());
    let err = decode(&mut Cursor::new(&wire)).expect_err("122 is not < 122");
    assert!(
        matches!(
            err,
            GameDecodeError::StringOverBound {
                units: 122,
                bound: 122,
                ..
            }
        ),
        "got {err:?}"
    );

    // 121 is admissible, and there is no NUL on the wire.
    let text: Vec<u16> = "a dialogue line".encode_utf16().collect();
    let mut wire = 412u16.to_le_bytes().to_vec();
    wire.extend_from_slice(&u16::try_from(text.len()).unwrap().to_le_bytes());
    for unit in &text {
        wire.extend_from_slice(&unit.to_le_bytes());
    }
    let mut cursor = Cursor::new(&wire);
    let message = decode(&mut cursor).expect("a short string decodes");
    assert!(cursor.is_empty(), "no NUL was consumed");
    let units: Vec<u16> = message.fields[0].text().expect("a text field").collect();
    assert_eq!(units, text);
}

/// The repeat group covers every remaining descriptor and runs exactly
/// `count` times -- the reading `descriptor.rs`'s
/// `repeat_groups_are_a_count_and_a_group_not_a_fixed_inline_array`
/// argues for. Opcode 26 is `{u16, repeat(64), u32}`, so `count` copies of
/// one `u32` follow the count byte.
#[test]
fn a_repeat_group_runs_exactly_count_times_over_the_descriptor_tail() {
    let mut wire = 26u16.to_le_bytes().to_vec();
    wire.extend_from_slice(&9u16.to_le_bytes()); // the leading u16
    wire.push(3); // the repeat count
    for page in 0..3u32 {
        wire.extend_from_slice(&page.to_le_bytes());
    }
    let mut cursor = Cursor::new(&wire);
    let message = decode(&mut cursor).expect("26 must decode");
    assert!(cursor.is_empty(), "exactly three iterations, not four");
    assert_eq!(
        message.fields,
        vec![
            Field::Int(9),
            Field::RepeatCount(3),
            Field::Int(0),
            Field::Int(1),
            Field::Int(2),
        ]
    );

    // Zero iterations is a five-byte message, which is the `min` that
    // `descriptor::wire_span` computes for this format.
    let mut wire = 26u16.to_le_bytes().to_vec();
    wire.extend_from_slice(&9u16.to_le_bytes());
    wire.push(0);
    let mut cursor = Cursor::new(&wire);
    let message = decode(&mut cursor).expect("an empty repeat decodes");
    assert!(cursor.is_empty());
    assert_eq!(message.fields, vec![Field::Int(9), Field::RepeatCount(0)]);
}

#[test]
fn an_over_long_repeat_count_is_refused() {
    let mut wire = 26u16.to_le_bytes().to_vec();
    wire.extend_from_slice(&0u16.to_le_bytes());
    wire.push(65);
    let err = decode(&mut Cursor::new(&wire)).expect_err("65 > 64");
    assert!(
        matches!(
            err,
            GameDecodeError::RepeatOverMax {
                count: 65,
                max: 64,
                ..
            }
        ),
        "got {err:?}"
    );
}

/// The five holes and everything past the table fail the lookup, and so
/// does an opcode carrying the outbound provenance bit.
#[test]
fn unregistered_opcodes_fail_the_lookup_exactly_as_the_client_does() {
    for opcode in [79u16, 85, 127, 330, 474, 487, 0xffff, 0x8000 | 32] {
        let wire = opcode.to_le_bytes();
        let err = decode(&mut Cursor::new(&wire)).expect_err("must not resolve");
        assert!(
            matches!(err, GameDecodeError::UnregisteredOpcode { opcode: got } if got == opcode),
            "opcode {opcode}: {err:?}"
        );
    }
}

/// A registered opcode whose descriptor list is not known is a distinct,
/// named failure -- and the docs on the variant say why it is fatal to the
/// stream rather than skippable.
///
/// No row of the generated table has that shape any more (every registered
/// row has a [`crate::game::table::FieldSource`] other than `Unknown`), so
/// the row comes from the table's test constructor.
#[test]
fn a_registered_opcode_without_a_field_list_is_its_own_error() {
    static ROW: Format = unlisted(318, 5);
    let wire = 318u16.to_le_bytes();
    let err = decode_in(&mut Cursor::new(&wire), |op| (op == 318).then_some(&ROW))
        .expect_err("not listed");
    assert!(
        matches!(
            err,
            GameDecodeError::UnknownFormat {
                opcode: 318,
                fmt_count: 5
            }
        ),
        "got {err:?}"
    );
    // And the real row decodes: `InventoryAdd` `{u16, u32, u16,
    // u8}`, a contradicted label.
    let mut wire = 318u16.to_le_bytes().to_vec();
    wire.extend_from_slice(&[7, 0, 1, 0, 0, 0, 2, 0, 3]);
    let message = decode(&mut Cursor::new(&wire)).expect("318 decodes");
    assert_eq!(
        message.fields,
        [Field::Int(7), Field::Int(1), Field::Int(2), Field::Int(3)]
    );
    assert_eq!(
        RECV_TABLE[318].contradicted_name(),
        "ITEM_MOVED_TO_LOCATION"
    );
}

/// Truncation is `Cursor`, and it is the variant a stream driver treats as
/// "need more bytes" rather than "malformed". Every prefix of a valid
/// message must produce it.
#[test]
fn every_truncation_of_a_valid_message_is_a_cursor_error() {
    let bytes = agent_create();
    for end in 0..bytes.len() {
        let err = decode(&mut Cursor::new(&bytes[..end]))
            .expect_err("a prefix cannot be a whole message");
        assert!(
            matches!(err, GameDecodeError::Cursor(_)),
            "prefix of {end} bytes gave {err:?}"
        );
    }
}

/// The walker is driven directly, with a descriptor list that never
/// reached registration validation -- the only route by which
/// `UnknownFieldType` and `MalformedFormat` are reachable.
#[test]
fn a_caller_supplied_descriptor_list_is_checked_rather_than_trusted() {
    let bytes = [0u8; 32];
    assert!(matches!(
        walk(&mut Cursor::new(&bytes), &[0x0d]),
        Err(GameDecodeError::UnknownFieldType { .. })
    ));
    assert!(matches!(
        walk(&mut Cursor::new(&bytes), &[0x006]),
        Err(GameDecodeError::MalformedFormat { .. })
    ));
    assert!(matches!(
        walk(&mut Cursor::new(&bytes), &[0x82b, 0x404]),
        Err(GameDecodeError::MalformedFormat { .. })
    ));
    assert!(matches!(
        walk(&mut Cursor::new(&bytes), &[0x304]),
        Err(GameDecodeError::MalformedFormat { .. })
    ));
    assert!(matches!(
        walk(&mut Cursor::new(&bytes), &[0x100c, 0x100c, 0x404]),
        Err(GameDecodeError::MalformedFormat { .. })
    ));
}
