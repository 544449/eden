// Test scaffolding only. Float comparisons are exact on purpose: every
// value below is a literal that round-trips through the file bytes
// unchanged, so an epsilon would hide a byte-order or offset error rather
// than tolerate one.
#![allow(
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "exact round-trip comparisons and arithmetic over small, known fixtures"
)]

use eden_core::CursorErrorKind;

use super::{
    LOCATIONS_CLIENT_MAX_ALLOC_BYTES, LOCATIONS_HEADER_LEN, LOCATIONS_MAGIC,
    LOCATIONS_MIN_PAYLOAD_LEN, LOCATIONS_MIN_SIZED_PAYLOAD_LEN, LOCATIONS_RECORD_LEN,
    LOCATIONS_VERSION, LocationPoint, Locations, LocationsError, LocationsFraming,
    MAP_PARAMETERS_LEN, MAP_PARAMETERS_MAGIC, MAP_PARAMETERS_REJECTED_LEN,
    MAP_PARAMETERS_STAMP_KEY, MAP_PARAMETERS_VERSION, MISSION_CLIENT_MAX_ALLOC_BYTES,
    MISSION_CLIENT_MIN_PAYLOAD_LEN, MISSION_MAGIC, MISSION_MIN_PAYLOAD_LEN,
    MISSION_ORIENTED_RECORD_LEN, MISSION_PLAIN_RECORD_LEN, MISSION_START_TYPES, MISSION_VERSION,
    MapParameters, MapParametersError, Mission, MissionError, WORLD_BLOCK_SIZE, WorldRect,
};

// -- builders ----------------------------------------------------------

/// One start record for lists 0 and 1: `{i32 x, i32 y, i8 angle, u32 label}`.
fn oriented(x: i32, y: i32, angle: i8, label: u32) -> Vec<u8> {
    let mut out = x.to_le_bytes().to_vec();
    out.extend_from_slice(&y.to_le_bytes());
    out.push(angle.to_le_bytes()[0]);
    out.extend_from_slice(&label.to_le_bytes());
    assert_eq!(out.len(), MISSION_ORIENTED_RECORD_LEN);
    out
}

/// One start record for list 2: `{f32 x, f32 y}`.
fn plain(x: f32, y: f32) -> Vec<u8> {
    let mut out = x.to_le_bytes().to_vec();
    out.extend_from_slice(&y.to_le_bytes());
    assert_eq!(out.len(), MISSION_PLAIN_RECORD_LEN);
    out
}

/// A counted list: `u16 count` then the records verbatim.
fn list(count: u16, records: &[Vec<u8>]) -> Vec<u8> {
    let mut out = count.to_le_bytes().to_vec();
    for r in records {
        out.extend_from_slice(r);
    }
    out
}

/// A whole `Mission` payload from three already-built lists, so a test can
/// forge one list without disturbing the others.
fn mission(view: [[f32; 3]; 2], lists: [&[u8]; MISSION_START_TYPES]) -> Vec<u8> {
    let mut out = MISSION_MAGIC.to_le_bytes().to_vec();
    out.push(MISSION_VERSION);
    for v in view {
        for c in v {
            out.extend_from_slice(&c.to_le_bytes());
        }
    }
    for l in lists {
        out.extend_from_slice(l);
    }
    out
}

/// A `Mission` payload with three empty lists.
fn empty_mission() -> Vec<u8> {
    let empty = list(0, &[]);
    mission([[0.0; 3]; 2], [&empty, &empty, &empty])
}

/// One `Locations` sub-record in the requested framing. `size` overrides
/// the declared length so a test can lie about it.
fn sub_record(framing: LocationsFraming, tag: u8, size: Option<u32>, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    if framing == LocationsFraming::Sized {
        let declared = size.unwrap_or_else(|| u32::try_from(body.len()).unwrap());
        out.extend_from_slice(&declared.to_le_bytes());
    }
    out.extend_from_slice(body);
    out
}

/// A `Locations` payload: the header, the given sub-records, a terminator.
fn locations(framing: LocationsFraming, records: &[Vec<u8>]) -> Vec<u8> {
    let mut out = LOCATIONS_MAGIC.to_le_bytes().to_vec();
    out.extend_from_slice(&LOCATIONS_VERSION.to_le_bytes());
    for r in records {
        out.extend_from_slice(r);
    }
    out.extend(sub_record(framing, 0xFF, Some(0), &[]));
    out
}

/// A location-set body: `u16 count` then `count` 16-byte records.
fn location_body(points: &[[f32; 4]]) -> Vec<u8> {
    let mut out = u16::try_from(points.len()).unwrap().to_le_bytes().to_vec();
    for p in points {
        for c in p {
            out.extend_from_slice(&c.to_le_bytes());
        }
    }
    out
}

/// A `MapParameters` payload. `stamp` is the **plaintext**; the builder
/// encrypts it, so a test states what it expects to read back.
fn map_parameters(rect: [f32; 4], flags: u32, stamp: [u32; 4]) -> Vec<u8> {
    let mut out = MAP_PARAMETERS_MAGIC.to_le_bytes().to_vec();
    out.push(MAP_PARAMETERS_VERSION);
    for v in rect {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&flags.to_le_bytes());
    for w in stamp {
        out.extend_from_slice(&(w ^ MAP_PARAMETERS_STAMP_KEY).to_le_bytes());
    }
    assert_eq!(out.len(), MAP_PARAMETERS_LEN);
    out
}

/// A retail-shaped rect: every bound a multiple of [`WORLD_BLOCK_SIZE`].
const RETAIL_RECT: [f32; 4] = [-6144.0, -12288.0, 6144.0, 12288.0];

// -- Mission -----------------------------------------------------------

#[test]
fn mission_minimum_valid_input_is_thirty_five_bytes() {
    let buf = empty_mission();
    assert_eq!(buf.len(), MISSION_MIN_PAYLOAD_LEN);
    // Pinned as a literal too, so a stride regression cannot quietly move
    // the floor and the constant together.
    assert_eq!(MISSION_MIN_PAYLOAD_LEN, 35);
    let m = Mission::parse(&buf).unwrap();
    assert_eq!(m.start_count(), 0);
    assert_eq!(m.consumed_bytes, buf.len());
    assert_eq!(m.starts.len(), MISSION_START_TYPES);
}

/// The client accepts 29 bytes, the header and vectors with no lists. Eden
/// treats the missing counts as truncation. Deliberate, and unreachable on
/// retail data.
#[test]
fn the_client_minimum_of_twenty_nine_bytes_is_rejected_here() {
    let buf = empty_mission();
    let short = &buf[..MISSION_CLIENT_MIN_PAYLOAD_LEN];
    assert_eq!(short.len(), 29);
    assert!(matches!(
        Mission::parse(short).unwrap_err(),
        MissionError::Cursor(_)
    ));
}

#[test]
fn mission_bad_magic_is_rejected() {
    let mut buf = empty_mission();
    buf[0] ^= 0xFF;
    assert!(matches!(
        Mission::parse(&buf).unwrap_err(),
        MissionError::BadMagic { .. }
    ));
}

/// The version is **one byte** at `+0x04`; a four-byte read would swallow
/// the first vector's `x` and still accept this payload.
#[test]
fn mission_version_is_one_byte_and_an_exact_equality() {
    let mut buf = empty_mission();
    buf[4] = MISSION_VERSION - 1;
    assert_eq!(
        Mission::parse(&buf).unwrap_err(),
        MissionError::UnsupportedVersion { found: 9 }
    );

    // The three bytes above the version byte are vector data, not part of
    // the version field: setting them must not change acceptance.
    let mut buf = empty_mission();
    buf[5] = 0xAB;
    buf[6] = 0xCD;
    buf[7] = 0xEF;
    assert!(Mission::parse(&buf).is_ok());
}

/// Lists 0 and 1 are 13-byte records that expand; list 2 is 8 bytes and
/// zero-fills the two fields the file does not carry.
#[test]
fn the_three_lists_have_two_different_on_disk_layouts() {
    let l0 = list(1, &[oriented(-100, 200, 0, u32::from_be_bytes(*b"next"))]);
    let l1 = list(
        2,
        &[
            oriented(1, 2, 127, u32::from_be_bytes(*b"town")),
            oriented(3, 4, -128, 0),
        ],
    );
    let l2 = list(1, &[plain(1.5, -2.5)]);
    let view = [[1.0, 2.0, -3.0], [1.5, 2.5, -7003.0]];
    let buf = mission(view, [&l0, &l1, &l2]);

    let m = Mission::parse(&buf).unwrap();
    assert_eq!(m.view, view);
    assert_eq!(m.consumed_bytes, buf.len(), "retail consumes exactly");
    assert_eq!(m.start_count(), 4);

    assert_eq!(m.starts[0][0].x, -100.0);
    assert_eq!(m.starts[0][0].y, 200.0);
    assert_eq!(m.starts[0][0].facing, 0.0);
    assert_eq!(m.starts[0][0].label_chars(), *b"next");

    assert_eq!(m.starts[1][1].x, 3.0);
    assert_eq!(m.starts[1][1].label, 0);

    // Type 2: coordinates are `f32` on disk, and the last two fields come
    // from the loader, not the file.
    assert_eq!(m.starts[2][0].x, 1.5);
    assert_eq!(m.starts[2][0].y, -2.5);
    assert_eq!(m.starts[2][0].facing, 0.0);
    assert_eq!(m.starts[2][0].label, 0);
}

/// `angle * PI / 127.0` over the signed byte.
#[test]
fn the_angle_byte_decodes_as_the_client_computes_it() {
    let l = list(
        3,
        &[
            oriented(0, 0, 127, 0),
            oriented(0, 0, -128, 0),
            oriented(0, 0, 64, 0),
        ],
    );
    let empty = list(0, &[]);
    let m = Mission::parse(&mission([[0.0; 3]; 2], [&l, &empty, &empty])).unwrap();

    let pi = std::f32::consts::PI;
    assert_eq!(
        m.starts[0][0].facing.to_bits(),
        (127.0 * pi / 127.0).to_bits()
    );
    assert_eq!(
        m.starts[0][1].facing.to_bits(),
        (-128.0 * pi / 127.0).to_bits()
    );
    assert_eq!(
        m.starts[0][2].facing.to_bits(),
        (64.0 * pi / 127.0).to_bits()
    );
    // A signed byte, not unsigned: 0x80 is -128, so the facing is negative.
    assert!(m.starts[0][1].facing < 0.0);
}

/// The label is little-endian, so its file bytes run backwards against the
/// multi-character literal an author wrote.
#[test]
fn the_label_is_a_multi_character_constant() {
    // File bytes 74 78 65 6e -> u32 0x6E657874 -> 'next'.
    let l = list(1, &[oriented(0, 0, 0, 0x6E65_7874)]);
    let empty = list(0, &[]);
    let buf = mission([[0.0; 3]; 2], [&l, &empty, &empty]);
    // Header 5 + two vectors 24 + the u16 count 2 + x 4 + y 4 + angle 1.
    assert_eq!(&buf[40..44], &[0x74, 0x78, 0x65, 0x6E]);

    let m = Mission::parse(&buf).unwrap();
    assert_eq!(m.starts[0][0].label, 0x6E65_7874);
    assert_eq!(m.starts[0][0].label_chars(), *b"next");
    // Carried raw: a four-digit label is NOT decoded into a mission id.
    let digits = list(1, &[oriented(0, 0, 0, u32::from_be_bytes(*b"0553"))]);
    let m = Mission::parse(&mission([[0.0; 3]; 2], [&digits, &empty, &empty])).unwrap();
    assert_eq!(m.starts[0][0].label, u32::from_be_bytes(*b"0553"));
    assert_ne!(m.starts[0][0].label, 553);
}

/// ⚠ The headline allocation defect: 33 bytes that declare two lists of
/// 65,535 records, 2,097,120 bytes if the counts are trusted.
#[test]
fn thirty_three_bytes_cannot_induce_two_megabytes() {
    let mut buf = MISSION_MAGIC.to_le_bytes().to_vec();
    buf.push(MISSION_VERSION);
    buf.extend_from_slice(&[0u8; 24]);
    buf.extend_from_slice(&u16::MAX.to_le_bytes());
    buf.extend_from_slice(&u16::MAX.to_le_bytes());
    assert_eq!(buf.len(), 33);

    let err = Mission::parse(&buf).unwrap_err();
    let MissionError::Cursor(e) = err else {
        panic!("expected a cursor error, got {err:?}");
    };
    assert_eq!(
        e.kind,
        CursorErrorKind::ImplausibleCount {
            count: u32::from(u16::MAX),
            stride: 13,
            available: 2,
        },
        "the count is refused against the bytes remaining, before anything is reserved"
    );

    // The figure the counts ask for, stated so the ratio is in the code
    // rather than in a comment.
    assert_eq!(MISSION_CLIENT_MAX_ALLOC_BYTES, 2_097_120);
    assert_eq!(MISSION_CLIENT_MAX_ALLOC_BYTES / buf.len(), 63_549);
}

/// Every list is bounded the same way, list 2 included.
#[test]
fn an_over_declared_count_is_refused_in_every_list() {
    let empty = list(0, &[]);
    for index in 0..MISSION_START_TYPES {
        let mut lists: [&[u8]; MISSION_START_TYPES] = [&empty, &empty, &empty];
        let forged = list(u16::MAX, &[]);
        lists[index] = &forged;
        let buf = mission([[0.0; 3]; 2], lists);
        let err = Mission::parse(&buf).unwrap_err();
        let MissionError::Cursor(e) = err else {
            panic!("list {index}: expected a cursor error, got {err:?}");
        };
        assert!(
            matches!(e.kind, CursorErrorKind::ImplausibleCount { .. }),
            "list {index}: {e:?}"
        );
    }
}

/// The client accepts a payload cut mid-list. Eden rejects it. Unreachable
/// on retail, and pinned so it stays a decision rather than an accident.
#[test]
fn a_truncated_list_is_rejected_where_the_client_succeeds_partially() {
    let l0 = list(1, &[oriented(1, 2, 3, 4)]);
    let l1 = list(1, &[oriented(5, 6, 7, 8)]);
    let l2 = list(0, &[]);
    let buf = mission([[0.0; 3]; 2], [&l0, &l1, &l2]);

    // Cut one byte off the last record of list 1.
    let cut = &buf[..buf.len() - 3];
    assert!(matches!(
        Mission::parse(cut).unwrap_err(),
        MissionError::Cursor(_)
    ));
    // The whole payload is fine, so the truncation is what was rejected.
    assert!(Mission::parse(&buf).is_ok());
}

#[test]
fn bytes_after_the_third_list_are_ignored_and_reported() {
    let mut buf = empty_mission();
    let end = buf.len();
    buf.extend_from_slice(b"trailing");
    let m = Mission::parse(&buf).unwrap();
    assert_eq!(m.consumed_bytes, end);
    assert!(m.consumed_bytes < buf.len());
}

// -- Locations ---------------------------------------------------------

/// The exact 13 bytes every stage-2 retail container carries, byte for
/// byte.
#[test]
fn the_retail_stage_two_payload_is_thirteen_empty_bytes() {
    let buf: [u8; 13] = [
        0xF8, 0x23, 0x09, 0x09, 0x00, 0x00, 0x00, 0x00, 0xFF, 0x00, 0x00, 0x00, 0x00,
    ];
    assert_eq!(buf.len(), LOCATIONS_MIN_SIZED_PAYLOAD_LEN);
    let l = Locations::parse(&buf, LocationsFraming::Sized).unwrap();
    assert!(l.is_empty());
    assert_eq!(l.consumed_bytes, buf.len());
}

/// The exact 9 bytes every stage-1 retail container carries — the same
/// header, a bare terminator, and **the payload a fixed 5-byte framing
/// would mis-parse**.
#[test]
fn the_retail_stage_one_payload_is_nine_empty_bytes() {
    let buf: [u8; 9] = [0xF8, 0x23, 0x09, 0x09, 0x00, 0x00, 0x00, 0x00, 0xFF];
    assert_eq!(buf.len(), LOCATIONS_MIN_PAYLOAD_LEN);
    let l = Locations::parse(&buf, LocationsFraming::BareTag).unwrap();
    assert!(l.is_empty());
    assert_eq!(l.consumed_bytes, buf.len());

    // Fed to the sized framing, it fails the `cursor + 5 <= end` test and is
    // reported corrupt, so the framing is the caller's choice and not read
    // off the payload.
    assert!(matches!(
        Locations::parse(&buf, LocationsFraming::Sized).unwrap_err(),
        LocationsError::Cursor(_)
    ));
}

#[test]
fn the_framing_selector_is_the_callers_mode_word() {
    assert_eq!(LocationsFraming::from_mode(0), LocationsFraming::Sized);
    assert_eq!(LocationsFraming::from_mode(2), LocationsFraming::Sized);
    assert_eq!(LocationsFraming::from_mode(1), LocationsFraming::BareTag);
    assert_eq!(LocationsFraming::from_mode(3), LocationsFraming::BareTag);
    assert_eq!(
        LocationsFraming::from_mode(u32::MAX),
        LocationsFraming::BareTag
    );
    assert_eq!(LocationsFraming::Sized.header_len(), 5);
    assert_eq!(LocationsFraming::BareTag.header_len(), 1);
}

/// ⚠ Synthetic only. No retail byte reaches this path — see the module
/// docs. Both tags, both framings, distinct values per field so a
/// transposed layout cannot pass.
#[test]
fn both_sets_decode_in_both_framings() {
    let set0 = [[1.0_f32, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 8.0]];
    let set1 = [[-1.0_f32, -2.0, -3.0, -4.0]];
    for framing in [LocationsFraming::Sized, LocationsFraming::BareTag] {
        let buf = locations(
            framing,
            &[
                sub_record(framing, 0, None, &location_body(&set0)),
                sub_record(framing, 1, None, &location_body(&set1)),
            ],
        );
        let l = Locations::parse(&buf, framing).unwrap();
        assert!(!l.is_empty());
        assert_eq!(l.consumed_bytes, buf.len());
        assert_eq!(l.sets[0].len(), 2);
        assert_eq!(l.sets[1].len(), 1);
        assert_eq!(
            l.sets[0][1],
            LocationPoint {
                x: 5.0,
                y: 6.0,
                unknown_08: 7.0,
                unknown_0c: 8.0,
            }
        );
        assert_eq!(l.sets[1][0].x, -1.0);
    }
}

#[test]
fn a_tag_above_one_is_rejected() {
    let framing = LocationsFraming::Sized;
    let buf = locations(
        framing,
        &[sub_record(framing, 2, None, &location_body(&[]))],
    );
    assert_eq!(
        Locations::parse(&buf, framing).unwrap_err(),
        LocationsError::UnknownTag {
            tag: 2,
            offset: LOCATIONS_HEADER_LEN,
        }
    );
}

/// Whether a repeated tag appends or replaces is not known, so the input is
/// refused. Empty sets too — an `Option`, not a `Vec::is_empty` test.
#[test]
fn a_repeated_tag_is_rejected_even_when_both_are_empty() {
    for framing in [LocationsFraming::Sized, LocationsFraming::BareTag] {
        let buf = locations(
            framing,
            &[
                sub_record(framing, 1, None, &location_body(&[])),
                sub_record(framing, 1, None, &location_body(&[])),
            ],
        );
        assert!(matches!(
            Locations::parse(&buf, framing).unwrap_err(),
            LocationsError::DuplicateSet { tag: 1, .. }
        ));
    }
}

/// The declared size and the record count are two readings of one length, so
/// a disagreement is refused.
#[test]
fn a_declared_size_that_disagrees_with_its_count_is_refused() {
    let framing = LocationsFraming::Sized;
    let body = location_body(&[[1.0, 2.0, 3.0, 4.0]]);
    assert_eq!(body.len(), 2 + LOCATIONS_RECORD_LEN);

    // Honest: accepted.
    let ok = locations(framing, &[sub_record(framing, 0, None, &body)]);
    assert!(Locations::parse(&ok, framing).is_ok());

    // Two bytes short of the count's implication, and still inside the
    // payload.
    let mut padded = body.clone();
    padded.extend_from_slice(&[0u8; 8]);
    let buf = locations(framing, &[sub_record(framing, 0, Some(2), &padded)]);
    assert_eq!(
        Locations::parse(&buf, framing).unwrap_err(),
        LocationsError::RecordSizeMismatch {
            tag: 0,
            offset: LOCATIONS_HEADER_LEN,
            declared: 2,
            count: 1,
        }
    );
}

#[test]
fn a_declared_size_past_the_end_of_the_payload_is_refused() {
    let framing = LocationsFraming::Sized;
    let buf = locations(
        framing,
        &[sub_record(framing, 0, Some(u32::MAX), &location_body(&[]))],
    );
    assert!(matches!(
        Locations::parse(&buf, framing).unwrap_err(),
        LocationsError::DeclaredSizeOverrunsPayload {
            tag: 0,
            declared: u32::MAX,
            ..
        }
    ));
}

/// ⚠ Seven forged bytes ask for `65,535 * 16` bytes. In the bare-tag framing
/// there is no declared size to compare with, so the count bound is the only
/// thing standing between a forged `u16` and a megabyte — which is why it is
/// tested in both framings.
#[test]
fn one_forged_sub_record_cannot_reserve_a_megabyte() {
    let header = {
        let mut h = LOCATIONS_MAGIC.to_le_bytes().to_vec();
        h.extend_from_slice(&LOCATIONS_VERSION.to_le_bytes());
        h
    };

    // Sized, size honest about the records it claims: refused at the size.
    let mut buf = header.clone();
    buf.push(0);
    buf.extend_from_slice(
        &u32::try_from(2 + LOCATIONS_CLIENT_MAX_ALLOC_BYTES)
            .unwrap()
            .to_le_bytes(),
    );
    buf.extend_from_slice(&u16::MAX.to_le_bytes());
    assert_eq!(
        buf.len() - LOCATIONS_HEADER_LEN,
        7,
        "the forged record is 7 bytes"
    );
    assert!(matches!(
        Locations::parse(&buf, LocationsFraming::Sized).unwrap_err(),
        LocationsError::DeclaredSizeOverrunsPayload { .. }
    ));

    // Sized, size understated so the record looks small: refused because
    // size and count disagree, still before any reservation.
    let mut buf = header.clone();
    buf.push(0);
    buf.extend_from_slice(&2u32.to_le_bytes());
    buf.extend_from_slice(&u16::MAX.to_le_bytes());
    assert!(matches!(
        Locations::parse(&buf, LocationsFraming::Sized).unwrap_err(),
        LocationsError::RecordSizeMismatch { .. }
    ));

    // Bare tag: three bytes, no size field at all, and the count bound is
    // the whole defence.
    let mut buf = header;
    buf.push(0);
    buf.extend_from_slice(&u16::MAX.to_le_bytes());
    let err = Locations::parse(&buf, LocationsFraming::BareTag).unwrap_err();
    let LocationsError::Cursor(e) = err else {
        panic!("expected a cursor error, got {err:?}");
    };
    assert_eq!(
        e.kind,
        CursorErrorKind::ImplausibleCount {
            count: u32::from(u16::MAX),
            stride: 16,
            available: 0,
        }
    );
    assert_eq!(LOCATIONS_CLIENT_MAX_ALLOC_BYTES, 1_048_560);
}

#[test]
fn a_payload_without_a_terminator_is_truncation() {
    for framing in [LocationsFraming::Sized, LocationsFraming::BareTag] {
        let mut buf = LOCATIONS_MAGIC.to_le_bytes().to_vec();
        buf.extend_from_slice(&LOCATIONS_VERSION.to_le_bytes());
        buf.extend(sub_record(framing, 0, None, &location_body(&[])));
        assert!(
            matches!(
                Locations::parse(&buf, framing).unwrap_err(),
                LocationsError::Cursor(_)
            ),
            "{framing:?}"
        );
    }
}

#[test]
fn locations_bad_magic_and_version_are_rejected() {
    let mut buf = locations(LocationsFraming::Sized, &[]);
    buf[0] ^= 0xFF;
    assert!(matches!(
        Locations::parse(&buf, LocationsFraming::Sized).unwrap_err(),
        LocationsError::BadMagic { .. }
    ));

    let mut buf = locations(LocationsFraming::Sized, &[]);
    buf[4] = 2;
    assert_eq!(
        Locations::parse(&buf, LocationsFraming::Sized).unwrap_err(),
        LocationsError::UnsupportedVersion { found: 2 }
    );
}

// -- Map Parameters ----------------------------------------------------

#[test]
fn map_parameters_decodes_every_field_from_its_own_bytes() {
    let stamp = [0x1234_5678, 1_100_000_000, 0xDEAD_BEEF, 0x0BAD_F00D];
    let buf = map_parameters(RETAIL_RECT, 0x0100_0021, stamp);
    assert_eq!(buf.len(), MAP_PARAMETERS_LEN);
    assert_eq!(MAP_PARAMETERS_LEN, 41);

    let p = MapParameters::parse(&buf).unwrap();
    assert_eq!(
        p.rect,
        WorldRect {
            min_x: RETAIL_RECT[0],
            min_y: RETAIL_RECT[1],
            max_x: RETAIL_RECT[2],
            max_y: RETAIL_RECT[3],
        }
    );
    assert_eq!(p.stamp, stamp);
    assert_eq!(p.build_time(), 1_100_000_000);
    assert_eq!(p.level(), 1);
    assert_eq!(p.flags_on_disk, 0x0100_0021);

    // The rect really is a rect, and it contains what Mission points are
    // measured against.
    assert!(p.rect.contains(0.0, 0.0));
    assert!(p.rect.contains(RETAIL_RECT[0], RETAIL_RECT[1]));
    assert!(!p.rect.contains(RETAIL_RECT[2] + 1.0, 0.0));
    assert!(!p.rect.contains(f32::NAN, 0.0));

    // 3072 = 32 cells x 96 world units -- terrain's block size.
    assert_eq!(WORLD_BLOCK_SIZE, 32.0 * 96.0);
    for v in RETAIL_RECT {
        assert_eq!(v % WORLD_BLOCK_SIZE, 0.0);
    }
}

#[test]
fn forty_bytes_is_truncation_and_forty_two_is_ignored_tail() {
    let buf = map_parameters(RETAIL_RECT, 1, [0; 4]);
    assert!(matches!(
        MapParameters::parse(&buf[..MAP_PARAMETERS_LEN - 1]).unwrap_err(),
        MapParametersError::Cursor(_)
    ));

    let mut long = buf.clone();
    long.push(0xAA);
    assert_eq!(
        MapParameters::parse(&long).unwrap(),
        MapParameters::parse(&buf).unwrap()
    );
}

/// A size of exactly 16 is rejected before the magic is read. Purpose unknown,
/// unreachable in retail, reproduced rather than tidied.
#[test]
fn a_sixteen_byte_payload_is_rejected_before_the_magic() {
    let buf = [0u8; MAP_PARAMETERS_REJECTED_LEN];
    assert_eq!(
        MapParameters::parse(&buf).unwrap_err(),
        MapParametersError::RejectedSize16,
        "not BadMagic: the size test runs first"
    );
    // A valid magic does not save it either, and neighbouring sizes take
    // the ordinary truncation path.
    let mut valid_magic = MAP_PARAMETERS_MAGIC.to_le_bytes().to_vec();
    valid_magic.resize(MAP_PARAMETERS_REJECTED_LEN, 0);
    assert_eq!(
        MapParameters::parse(&valid_magic).unwrap_err(),
        MapParametersError::RejectedSize16
    );
    assert!(matches!(
        MapParameters::parse(&[0u8; 15]).unwrap_err(),
        MapParametersError::BadMagic { .. }
    ));
}

#[test]
fn map_parameters_bad_magic_and_version_are_rejected() {
    let mut buf = map_parameters(RETAIL_RECT, 1, [0; 4]);
    buf[0] ^= 0xFF;
    assert!(matches!(
        MapParameters::parse(&buf).unwrap_err(),
        MapParametersError::BadMagic { .. }
    ));

    let mut buf = map_parameters(RETAIL_RECT, 1, [0; 4]);
    buf[4] = 3;
    assert_eq!(
        MapParameters::parse(&buf).unwrap_err(),
        MapParametersError::UnsupportedVersion { found: 3 }
    );
}

/// Both flag rewrites, and the authored value kept alongside them.
#[test]
fn the_flag_dword_is_normalised_as_the_loader_normalises_it() {
    // Level 0 -> 1, other bits untouched.
    let p = MapParameters::parse(&map_parameters(RETAIL_RECT, 0x0000_0011, [0; 4])).unwrap();
    assert_eq!(p.flags, 0x0100_0011);
    assert_eq!(p.flags_on_disk, 0x0000_0011);
    assert_eq!(p.level(), 1);

    // Level 1 and 2: neither rule fires.
    for level in 1u32..=2 {
        let on_disk = level << 24 | 0x08;
        let p = MapParameters::parse(&map_parameters(RETAIL_RECT, on_disk, [0; 4])).unwrap();
        assert_eq!(p.flags, on_disk, "level {level} must be left alone");
        assert_eq!(p.level(), u8::try_from(level).unwrap());
    }

    // Level >= 3 implies bit 0x20, whether or not the file already set it.
    for level in 3u32..=5 {
        let on_disk = level << 24 | 0x01;
        let p = MapParameters::parse(&map_parameters(RETAIL_RECT, on_disk, [0; 4])).unwrap();
        assert_eq!(p.flags, on_disk | 0x20);
        assert_eq!(p.flags_on_disk, on_disk);
        assert_eq!(p.level(), u8::try_from(level).unwrap());
    }

    // The level-0 rewrite must not drag 0x20 in with it.
    let p = MapParameters::parse(&map_parameters(RETAIL_RECT, 0, [0; 4])).unwrap();
    assert_eq!(p.flags, 0x0100_0000);
}

/// The key, and the two words it is made of, so a copying error in either
/// shows up as a failing test rather than as maps decrypting to garbage.
#[test]
fn the_stamp_key_is_the_documented_hash_derivation() {
    // The two words the key is made of.
    let whole: u32 = 0x1AC1_B0C4;
    let tail: u32 = 0x0BBA_7FE2;
    assert_eq!(whole ^ tail.wrapping_mul(2), MAP_PARAMETERS_STAMP_KEY);
    assert_eq!(MAP_PARAMETERS_STAMP_KEY, 0x0DB5_4F00);

    // And the decrypt is a plain XOR of each dword with that one key: the
    // ciphertext of a known plaintext is the plaintext XOR the key.
    let stamp = [0x0000_0000, 1_351_000_000, 0xFFFF_FFFF, 0x0DB5_4F00];
    let buf = map_parameters(RETAIL_RECT, 1, stamp);
    assert_eq!(&buf[25..29], &MAP_PARAMETERS_STAMP_KEY.to_le_bytes());
    let p = MapParameters::parse(&buf).unwrap();
    assert_eq!(p.stamp, stamp);
    assert_eq!(p.stamp[3], 0x0DB5_4F00);
    assert_eq!(p.build_time(), 1_351_000_000);
}

mod properties {
    use super::{
        LOCATIONS_MAGIC, LOCATIONS_VERSION, Locations, LocationsFraming, MISSION_MAGIC,
        MISSION_VERSION, MapParameters, Mission,
    };

    quickcheck::quickcheck! {
        /// No byte sequence makes any of the three parsers panic.
        fn qc_parse_never_panics(bytes: Vec<u8>) -> bool {
            let _ = Mission::parse(&bytes);
            let _ = MapParameters::parse(&bytes);
            let _ = Locations::parse(&bytes, LocationsFraming::Sized);
            let _ = Locations::parse(&bytes, LocationsFraming::BareTag);
            true
        }

        /// A valid header followed by arbitrary bytes reaches deep into
        /// the three list walks -- every count, every float -- and still
        /// never panics, never yields more points than the payload could
        /// hold, and never claims to have consumed more than it was given.
        fn qc_mission_with_a_valid_header(counts: (u16, u16, u16), tail: Vec<u8>) -> bool {
            let mut buf = MISSION_MAGIC.to_le_bytes().to_vec();
            buf.push(MISSION_VERSION);
            buf.extend_from_slice(&[0u8; 24]);
            buf.extend_from_slice(&counts.0.to_le_bytes());
            buf.extend_from_slice(&counts.1.to_le_bytes());
            buf.extend_from_slice(&counts.2.to_le_bytes());
            buf.extend(tail);
            let len = buf.len();
            match Mission::parse(&buf) {
                // Every record costs at least 8 disk bytes, so the decoded
                // heap can never exceed twice the payload.
                Ok(m) => m.start_count() * 16 <= 2 * len && m.consumed_bytes <= len,
                Err(_) => true,
            }
        }

        /// The same for `Locations`, in both framings: a valid header, a
        /// forged tag and count, arbitrary tail.
        fn qc_locations_with_a_valid_header(tag: u8, count: u16, tail: Vec<u8>) -> bool {
            [LocationsFraming::Sized, LocationsFraming::BareTag]
                .into_iter()
                .all(|framing| {
                    let mut buf = LOCATIONS_MAGIC.to_le_bytes().to_vec();
                    buf.extend_from_slice(&LOCATIONS_VERSION.to_le_bytes());
                    buf.push(tag);
                    if framing == LocationsFraming::Sized {
                        buf.extend_from_slice(&u32::from(count).to_le_bytes());
                    }
                    buf.extend_from_slice(&count.to_le_bytes());
                    buf.extend_from_slice(&tail);
                    let len = buf.len();
                    match Locations::parse(&buf, framing) {
                        Ok(l) => {
                            l.sets.iter().map(Vec::len).sum::<usize>() * 16 <= len
                                && l.consumed_bytes <= len
                        }
                        Err(_) => true,
                    }
                })
        }
    }
}
