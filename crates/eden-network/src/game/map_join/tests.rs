use super::{MAX_EVENTS, MAX_MANIFEST_BYTES, MapJoin, MapJoinEvent, decompress_array};
use crate::game::decode::{Field, Message};
use crate::game::table::find_recv;

fn message(opcode: u16, fields: Vec<Field<'static>>) -> Message<'static> {
    Message {
        format: find_recv(opcode).expect("a registered opcode"),
        fields,
        wire_len: 0,
    }
}

fn int(v: u32) -> Field<'static> {
    Field::Int(v)
}

fn array(bytes: &'static [u8]) -> Field<'static> {
    Field::Array {
        elements: bytes,
        element_bytes: 1,
        reserve: 1024,
    }
}

/// 72, then +0x1FF (`FE 00 01`), +0x7B (`7A`), `FE B3 03` (+0x03B3 + 0xFF), +5
/// (`FF 05000000`): a phase-1 list with each delta form.
const LIST: &[u8] = &[
    0x05, 0x00, 0x48, 0x00, 0x00, 0x00, 0xfe, 0x00, 0x01, 0x7a, 0xfe, 0xb3, 0x03, 0xff, 0x05, 0x00,
    0x00, 0x00,
];

#[test]
fn decompress_array_reads_every_delta_form() {
    let first = 72_u32;
    let a = first + 0x0100 + 0xFF;
    let b = a + 0x7A + 1;
    let c = b + 0x03B3 + 0xFF;
    let d = c + 5;
    assert_eq!(decompress_array(LIST), Some(vec![first, a, b, c, d]));
}

#[test]
fn decompress_array_refuses_what_the_client_refuses() {
    assert_eq!(decompress_array(&[]), Some(vec![]));
    assert_eq!(decompress_array(&[0, 0, 9, 9]), Some(vec![]), "count 0");
    assert_eq!(decompress_array(&[1]), None, "one byte");
    assert_eq!(decompress_array(&[1, 0, 1, 2]), None, "no first word");
    assert_eq!(
        decompress_array(&[1, 0, 1, 0, 0, 0, 0xfe, 1]),
        None,
        "cut u16 delta"
    );
    assert_eq!(
        decompress_array(&[1, 0, 1, 0, 0, 0, 0xff, 1, 2]),
        None,
        "cut u32 delta"
    );
    // The value wraps as the client's `u32` add does.
    assert_eq!(
        decompress_array(&[2, 0, 0xff, 0xff, 0xff, 0xff, 0]),
        Some(vec![u32::MAX, 0])
    );
}

#[test]
fn the_three_load_messages_give_their_fields() {
    let mut join = MapJoin::new();
    // 409 {player, map, u8, u32, u8, u8}; 405 {file, xy, plane, u8, u8, time}.
    join.observe(&message(
        409,
        vec![int(1), int(220), int(0), int(0), int(0), int(0)],
    ));
    join.observe(&message(
        405,
        vec![
            int(157_179),
            Field::Vector(&[0; 8]),
            int(0),
            int(0),
            int(0),
            Field::Blob(&[0; 8]),
        ],
    ));
    let mut reconnect = vec![
        int(1),
        int(214),
        int(1),
        int(0),
        int(0),
        int(0),
        int(156_827),
    ];
    reconnect.extend([Field::Vector(&[0; 8]), int(0), int(0x7f), int(0)]);
    reconnect.extend([Field::Text(&[]), Field::Blob(&[0; 8])]);
    join.observe(&message(420, reconnect));
    assert_eq!(
        join.take(),
        vec![
            MapJoinEvent::MapData { map_id: 220 },
            MapJoinEvent::LoadMap {
                map_file_id: 157_179
            },
            MapJoinEvent::Reconnect {
                map_id: 214,
                map_file_id: 156_827
            },
        ]
    );
    assert!(join.take().is_empty(), "taken once");
}

#[test]
fn a_manifest_is_phase_ones_list_closed_by_complete() {
    let mut join = MapJoin::new();
    join.observe(&message(408, vec![int(0)]));
    join.observe(&message(406, vec![array(&[1, 0, 9, 0, 0, 0])]));
    join.observe(&message(408, vec![int(1)]));
    // Phase 1 arrives in two chunks, split inside a delta.
    join.observe(&message(406, vec![array(&LIST[..7])]));
    join.observe(&message(406, vec![array(&LIST[7..])]));
    join.observe(&message(407, vec![int(3), int(220), int(0x1234)]));
    let events = join.take();
    let [
        MapJoinEvent::Manifest {
            kind,
            mission,
            version,
            files,
        },
    ] = events.as_slice()
    else {
        panic!("one manifest: {events:?}");
    };
    assert_eq!((*kind, *mission, *version), (3, 220, 0x1234));
    assert_eq!(files.len(), 5);
    assert_eq!(files.first(), Some(&72));

    // The buffers reset: the next manifest does not inherit this one's bytes.
    join.observe(&message(407, vec![int(0), int(4), int(0)]));
    assert_eq!(
        join.take(),
        vec![MapJoinEvent::Manifest {
            kind: 0,
            mission: 4,
            version: 0,
            files: vec![]
        }]
    );
}

#[test]
fn malformed_and_out_of_order_messages_yield_nothing_and_are_counted() {
    let mut join = MapJoin::new();
    join.observe(&message(409, vec![int(1)]));
    join.observe(&message(409, vec![int(1), int(70_000)]));
    join.observe(&message(405, vec![]));
    join.observe(&message(407, vec![int(3)]));
    // A chunk before any phase is kept nowhere; a cut list drops its manifest.
    join.observe(&message(406, vec![array(&[1, 0, 1, 0, 0, 0])]));
    join.observe(&message(408, vec![int(1)]));
    join.observe(&message(406, vec![array(&[2, 0, 1, 0, 0, 0, 0xfe])]));
    join.observe(&message(407, vec![int(3), int(5), int(0)]));
    // `415` whose count disagrees with its pairs.
    join.observe(&message(415, vec![Field::RepeatCount(2), int(4), int(1)]));
    assert_eq!(join.take(), Vec::new());
    assert_eq!(join.malformed(), 6);
}

#[test]
fn a_prefetch_batch_is_its_pairs() {
    let mut join = MapJoin::new();
    join.observe(&message(
        415,
        vec![Field::RepeatCount(2), int(449), int(7), int(7), int(9)],
    ));
    assert_eq!(
        join.take(),
        vec![MapJoinEvent::PrefetchBatch(vec![(449, 7), (7, 9)])]
    );
}

#[test]
fn the_queue_and_the_manifest_are_bounded() {
    static BIG: [u8; 1024] = [0; 1024];
    let mut join = MapJoin::new();
    for m in 0..u16::try_from(MAX_EVENTS + 3).expect("small") {
        join.observe(&message(409, vec![int(1), int(u32::from(m))]));
    }
    let events = join.take();
    assert_eq!(events.len(), MAX_EVENTS);
    assert_eq!(events.first(), Some(&MapJoinEvent::MapData { map_id: 3 }));
    assert_eq!(join.dropped(), 3);

    join.observe(&message(408, vec![int(1)]));
    for _ in 0..=MAX_MANIFEST_BYTES.div_ceil(BIG.len()) {
        join.observe(&message(406, vec![array(&BIG)]));
    }
    join.observe(&message(407, vec![int(3), int(9), int(0)]));
    assert_eq!(
        join.take(),
        vec![MapJoinEvent::Manifest {
            kind: 3,
            mission: 9,
            version: 0,
            files: vec![]
        }],
        "an overrun manifest keeps its mission and drops its list"
    );
    assert_eq!(join.dropped(), 4);
}

#[test]
fn the_two_requests_encode_to_the_expected_bytes() {
    use crate::game::build::SendBuild;
    use crate::game::ctos::{encode_request_prefetch_batch, encode_request_prefetch_manifest};
    use crate::game::error::GameEncodeError;
    // CtoS 147 {u16 mission}.
    assert_eq!(
        encode_request_prefetch_manifest(449, false).expect("147"),
        vec![0x93, 0x00, 0xc1, 0x01]
    );
    // CtoS 146 {u16 n, u8 mask[n]}.
    assert_eq!(
        encode_request_prefetch_batch(&[0xf0, 0x03], SendBuild::B38888, true).expect("146"),
        vec![0x92, 0x80, 0x02, 0x00, 0xf0, 0x03]
    );
    assert!(encode_request_prefetch_batch(&[0; 116], SendBuild::B38888, false).is_ok());
    assert_eq!(
        encode_request_prefetch_batch(&[0; 117], SendBuild::B38888, false),
        Err(GameEncodeError::ArrayOverReserve {
            count: 117,
            reserve: 116
        })
    );
}
