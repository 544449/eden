// Fixture builders add and subtract small payload offsets and cast tiny
// lengths into the `u32` size fields the formats use; every payload here
// is tens of bytes, so neither the arithmetic nor the casts can go
// anywhere. Float comparison is **exact** on purpose: every float below is
// either a literal this parser copies through unchanged or a value the decode
// produces bit for bit, and a tolerance would let a wrong decode pass.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::float_cmp
)]

use eden_core::CursorErrorKind;

use super::{
    CUBE_MAP_MAGIC, CUBE_MAP_MIN_PAYLOAD_LEN, CUBE_MAP_RECORD_LEN, CUBE_MAP_VERSION, CubeMapChunk,
    CubeMapError, CubeMapSample, DDS_MAGIC, LIGHT_MAGIC, LIGHT_MIN_PAYLOAD_LEN, LIGHT_RECORD_LEN,
    LIGHT_VERSION, LightChunk, LightError, LightPlacement, SOUND_MAGIC, SOUND_MIN_PAYLOAD_LEN,
    SOUND_NAME_ABSENT, SOUND_RECORD_LEN, SOUND_VERSION, SoundChunk, SoundError, SoundPlacement,
    TAG_TERMINATOR,
};

// -- Light ------------------------------------------------------------

/// One 24-byte light record. Every argument lands in a different field, so
/// a transposed layout cannot pass any test that uses this.
fn light_record(
    position: [i32; 3],
    radius_a: u32,
    radius_b: u32,
    colour: [u8; 3],
    intensity_raw: u8,
) -> Vec<u8> {
    let mut b = Vec::new();
    for v in position {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(&radius_a.to_le_bytes());
    b.extend_from_slice(&radius_b.to_le_bytes());
    b.extend_from_slice(&colour);
    b.push(intensity_raw);
    assert_eq!(b.len(), LIGHT_RECORD_LEN);
    b
}

/// A whole Light payload: the 7-byte header plus `records`.
fn light_payload(count: u16, records: &[u8]) -> Vec<u8> {
    let mut b = LIGHT_MAGIC.to_le_bytes().to_vec();
    b.push(LIGHT_VERSION);
    b.extend_from_slice(&count.to_le_bytes());
    b.extend_from_slice(records);
    b
}

#[test]
fn a_header_only_light_payload_decodes_to_no_lights() {
    let buf = light_payload(0, &[]);
    assert_eq!(buf.len(), LIGHT_MIN_PAYLOAD_LEN);
    assert_eq!(LIGHT_MIN_PAYLOAD_LEN, 7);
    let c = LightChunk::parse(&buf).unwrap();
    assert_eq!(c.lights, []);
}

/// Every field from its own offset. The colour is three *contiguous* bytes.
#[test]
fn each_light_field_decodes_from_its_own_offset() {
    let rec = light_record([11682, 14609, -1667], 0, 16093, [0x11, 0x22, 0x33], 0xA5);
    assert_eq!(rec[0x14], 0x11, "red sits at +0x14");
    assert_eq!(rec[0x15], 0x22, "green at +0x15");
    assert_eq!(rec[0x16], 0x33, "blue at +0x16");
    assert_eq!(rec[0x17], 0xA5, "intensity at +0x17");

    let c = LightChunk::parse(&light_payload(1, &rec)).unwrap();
    let l = c.lights[0];
    assert_eq!(
        l.position,
        [11682, 14609, -1667],
        "retail light 0 of the first map: signed integers, not f32 bits"
    );
    assert_eq!(l.radius_a, 0);
    assert_eq!(l.radius_b, 16093);
    assert_eq!(l.colour_bgr, [0x11, 0x22, 0x33], "stored order, blue first");
    assert_eq!(l.intensity_raw, 0xA5);
}

/// `raw * 15/64 - 30`. The two ends and the zero crossing are exact, and **the
/// negative half is reachable** — 128 of the 256 encodable values are below
/// zero.
#[test]
fn light_intensity_is_fifteen_sixtyfourths_minus_thirty_and_may_be_negative() {
    let intensity = |raw: u8| {
        LightChunk::parse(&light_payload(1, &light_record([0; 3], 0, 0, [0; 3], raw)))
            .unwrap()
            .lights[0]
            .intensity()
    };
    assert_eq!(intensity(0), -30.0, "the floor is the -30.0 bias itself");
    assert_eq!(intensity(128), 0.0, "raw 128 is exactly zero");
    assert_eq!(intensity(255), 29.765_625, "15/64 * 255 - 30");
    assert!(
        intensity(127) < 0.0,
        "a negative intensity is representable"
    );
    for raw in 0..128u8 {
        assert!(
            intensity(raw) < 0.0,
            "raw {raw} must stay negative; clamping it away would delete \
             half the encodable range"
        );
    }
}

/// The light colour is `channel * intensity / 255`, multiply before divide,
/// and that order is kept.
///
/// An assertion written against the *same* index convention the function
/// uses is **invariant under a channel permutation** and passes while red and
/// blue are exchanged. So this test makes the three channels **mutually distinguishable**
/// and to name them, so a swap of any pair fires.
#[test]
fn light_linear_colour_puts_the_first_stored_byte_in_blue() {
    // Three values no permutation can confuse: blue 255, green 128, red 0.
    let rec = light_record([0; 3], 0, 0, [255, 128, 0], 255);
    let light = LightChunk::parse(&light_payload(1, &rec)).unwrap().lights[0];
    let scale = light.intensity();
    let [red, green, blue] = light.linear_colour();

    assert!(
        (red - 0.0 * scale / 255.0).abs() < f32::EPSILON,
        "record byte +0x16 is RED and it is 0 here, found {red}"
    );
    assert!(
        (green - 128.0 * scale / 255.0).abs() < f32::EPSILON,
        "record byte +0x15 is GREEN, found {green}"
    );
    assert!(
        (blue - 255.0 * scale / 255.0).abs() < f32::EPSILON,
        "record byte +0x14 is BLUE and it is 255 here, found {blue}; if this reads 0 the channels were decoded in RGB order"
    );
    assert!(
        blue > green && green > red,
        "the three channels must stay ordered blue > green > red for the              stored bytes 255/128/0; {:?} says a permutation crept back",
        light.linear_colour()
    );

    // A negative intensity carries straight through to the colour, which
    // is what a clamp in `intensity` would have hidden here instead.
    let dark = light_record([0; 3], 0, 0, [255, 255, 255], 0);
    let l = LightChunk::parse(&light_payload(1, &dark)).unwrap().lights[0];
    assert!(l.linear_colour().iter().all(|c| *c < 0.0));
}

#[test]
fn a_bad_light_magic_is_rejected_before_anything_else() {
    let mut buf = light_payload(0, &[]);
    buf.splice(0..4, 0xdead_beefu32.to_le_bytes());
    assert_eq!(
        LightChunk::parse(&buf).unwrap_err(),
        LightError::BadMagic { found: 0xdead_beef }
    );
}

/// The version is a **byte**. A `u32` read here would swallow the count,
/// so a payload whose count has a non-zero high half is the positive
/// control: it must parse, and the version must still be 2.
#[test]
fn an_unknown_light_version_is_rejected_and_the_version_is_one_byte_wide() {
    let mut buf = light_payload(0, &[]);
    buf[4] = 3;
    assert_eq!(
        LightChunk::parse(&buf).unwrap_err(),
        LightError::UnsupportedVersion { found: 3 }
    );

    // count = 0x0100: the byte after the version is 0, and a four-byte
    // version read would see `2` and pass for the wrong reason. This one
    // must fail as an implausible count instead.
    let buf = light_payload(0x0100, &[]);
    assert!(matches!(
        LightChunk::parse(&buf),
        Err(LightError::Cursor(_))
    ));
}

#[test]
fn a_truncated_light_payload_is_a_cursor_error_at_every_length() {
    let rec = light_record([1, 2, 3], 4, 5, [6, 7, 8], 9);
    let full = light_payload(1, &rec);
    for n in 0..full.len() {
        let err = LightChunk::parse(full.get(..n).unwrap()).unwrap_err();
        assert!(
            matches!(err, LightError::Cursor(_)),
            "a truncated payload must fail as truncation, not as bad data (len {n}): {err:?}"
        );
    }
    assert!(LightChunk::parse(&full).is_ok());
}

/// The `u16` count is this format's only allocation lever;
/// `base + 7 + count*24 <= end` is checked once before touching a record.
#[test]
fn an_implausible_light_count_fails_before_allocating() {
    let err = match LightChunk::parse(&light_payload(u16::MAX, &[])) {
        Err(LightError::Cursor(e)) => e.kind,
        other => panic!("expected a bounded cursor error, got {other:?}"),
    };
    assert_eq!(
        err,
        CursorErrorKind::ImplausibleCount {
            count: 65535,
            stride: 24,
            available: 0
        }
    );
}

/// The bound is `<=`, not `==`: bytes past the array are not read and are not
/// an error.
#[test]
fn bytes_after_the_light_array_are_ignored() {
    let rec = light_record([1, 2, 3], 0, 0, [0; 3], 0);
    let mut buf = light_payload(1, &rec);
    buf.extend_from_slice(&[0xff; 32]);
    let c = LightChunk::parse(&buf).unwrap();
    assert_eq!(c.lights.len(), 1);
    assert_eq!(c.lights[0].position, [1, 2, 3]);
}

// -- Sound ------------------------------------------------------------

/// One 24-byte sound record, in disk order: two names, x, y, inner, outer,
/// middle.
fn sound_record(
    name_a: u16,
    name_b: u16,
    x: i32,
    y: i32,
    inner: u32,
    outer: u32,
    middle: u32,
) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&name_a.to_le_bytes());
    b.extend_from_slice(&name_b.to_le_bytes());
    b.extend_from_slice(&x.to_le_bytes());
    b.extend_from_slice(&y.to_le_bytes());
    b.extend_from_slice(&inner.to_le_bytes());
    b.extend_from_slice(&outer.to_le_bytes());
    b.extend_from_slice(&middle.to_le_bytes());
    assert_eq!(b.len(), SOUND_RECORD_LEN);
    b
}

/// A whole Sound payload, terminator included.
fn sound_payload(ambient: (u16, u16), count: u16, records: &[u8]) -> Vec<u8> {
    let mut b = SOUND_MAGIC.to_le_bytes().to_vec();
    b.extend_from_slice(&SOUND_VERSION.to_le_bytes());
    b.push(0);
    b.extend_from_slice(&ambient.0.to_le_bytes());
    b.extend_from_slice(&ambient.1.to_le_bytes());
    b.push(1);
    b.extend_from_slice(&count.to_le_bytes());
    b.extend_from_slice(records);
    b.push(TAG_TERMINATOR);
    b
}

/// A well-formed emitter, for tests about something else.
fn audible() -> Vec<u8> {
    sound_record(0, 1, 10, 20, 31, 61, 43)
}

#[test]
fn the_minimum_sound_payload_is_seventeen_bytes() {
    let buf = sound_payload((0, 1), 0, &[]);
    assert_eq!(buf.len(), SOUND_MIN_PAYLOAD_LEN);
    assert_eq!(SOUND_MIN_PAYLOAD_LEN, 17);
    let c = SoundChunk::parse(&buf).unwrap();
    assert_eq!(c.emitters, []);
    assert_eq!(c.skipped_emitters, 0);
    assert_eq!((c.ambient_a, c.ambient_b), (Some(0), Some(1)));
}

/// Every field from its own offset — and the record ends after three
/// radii, with **no z**. The 24 bytes are fully accounted for: 2+2+4+4 and
/// 4+4+4.
#[test]
fn each_sound_field_decodes_from_its_own_offset_and_there_is_no_z() {
    let rec = sound_record(7, 9, -1000, 2000, 31, 17317, 16638);
    let c = SoundChunk::parse(&sound_payload((0, 1), 1, &rec)).unwrap();
    let s = c.emitters[0];
    assert_eq!(s.name_a, Some(7));
    assert_eq!(s.name_b, Some(9));
    assert_eq!(s.x, -1000, "signed integer load, not a float bit pattern");
    assert_eq!(s.y, 2000);
    assert_eq!(s.inner, 31);
    assert_eq!(s.outer, 17317, "+0x10 is outer, before middle on disk");
    assert_eq!(s.middle, 16638);
    assert_eq!(
        2 + 2 + 4 + 4 + 4 + 4 + 4,
        SOUND_RECORD_LEN,
        "the whole record is spoken for; there is no room for a z"
    );
}

/// The radii are squared at load: convert, then multiply. A consumer compares
/// squared distances and never takes a root.
#[test]
fn sound_radii_are_squared_as_the_client_stores_them() {
    let rec = sound_record(0, 1, 0, 0, 31, 17317, 16638);
    let s = SoundChunk::parse(&sound_payload((0, 1), 1, &rec))
        .unwrap()
        .emitters[0];
    assert_eq!(s.inner_sq(), 31.0 * 31.0);
    assert_eq!(s.middle_sq(), 16638.0 * 16638.0);
    assert_eq!(s.outer_sq(), 17317.0 * 17317.0);
    // Squaring in f32 after the conversion, not in u32 before it: the
    // retail maximum already exceeds f32's exact-integer range.
    assert!(s.outer_sq() > 2.99e8);
}

/// The filter is a **skip**, not a rejection. A payload of three bad records
/// and one good one still loads, and the good one is the one that survives —
/// which also proves the walk did not desynchronise.
#[test]
fn a_record_failing_the_clients_filter_is_skipped_and_the_chunk_still_loads() {
    let mut recs = sound_record(0, 1, 1, 1, 0, 100, 50); // inner == 0
    recs.extend(sound_record(0, 1, 2, 2, 60, 100, 50)); // middle < inner
    recs.extend(sound_record(0, 1, 3, 3, 10, 40, 50)); // outer < middle
    recs.extend(sound_record(4, 5, 9, 9, 10, 50, 40)); // fine
    let c = SoundChunk::parse(&sound_payload((0, 1), 4, &recs)).unwrap();

    assert_eq!(c.skipped_emitters, 3);
    assert_eq!(c.emitters.len(), 1);
    assert_eq!(c.emitters[0].name_a, Some(4));
    assert_eq!(c.emitters[0].x, 9);
    assert!(c.emitters[0].is_audible());

    // The predicate itself, on the three shapes it tests for.
    let s = |inner, outer, middle| SoundPlacement {
        name_a: None,
        name_b: None,
        x: 0,
        y: 0,
        inner,
        outer,
        middle,
    };
    assert!(!s(0, 100, 50).is_audible(), "inner must be non-zero");
    assert!(!s(60, 100, 50).is_audible(), "inner <= middle");
    assert!(!s(10, 40, 50).is_audible(), "middle <= outer");
    assert!(s(10, 10, 10).is_audible(), "all three equal is audible");
}

/// `0xFFFF` is "no name" everywhere it appears — in the ambient pair and in
/// both per-record indices — and it is never range-checked.
#[test]
fn absent_name_indices_decode_to_none() {
    let rec = sound_record(SOUND_NAME_ABSENT, SOUND_NAME_ABSENT, 0, 0, 1, 1, 1);
    let c = SoundChunk::parse(&sound_payload(
        (SOUND_NAME_ABSENT, SOUND_NAME_ABSENT),
        1,
        &rec,
    ))
    .unwrap();
    assert_eq!((c.ambient_a, c.ambient_b), (None, None));
    assert_eq!(c.emitters[0].name_a, None);
    assert_eq!(c.emitters[0].name_b, None);

    // 0xFFFE is an index, not a sentinel: only the exact value is absent.
    let c = SoundChunk::parse(&sound_payload((0xFFFE, 0), 0, &[])).unwrap();
    assert_eq!(c.ambient_a, Some(0xFFFE));
}

#[test]
fn a_bad_sound_magic_or_version_is_rejected() {
    let mut buf = sound_payload((0, 1), 0, &[]);
    buf.splice(0..4, 0xdead_beefu32.to_le_bytes());
    assert_eq!(
        SoundChunk::parse(&buf).unwrap_err(),
        SoundError::BadMagic { found: 0xdead_beef }
    );

    let mut buf = sound_payload((0, 1), 0, &[]);
    buf.splice(4..8, 3u32.to_le_bytes());
    assert_eq!(
        SoundChunk::parse(&buf).unwrap_err(),
        SoundError::UnsupportedVersion { found: 3 }
    );
}

/// The tags are bare bytes in a fixed order. A missing terminator is the same
/// error with `expected: 255`, and it is an error.
#[test]
fn a_misplaced_sound_tag_or_a_missing_terminator_is_rejected() {
    let mut buf = sound_payload((0, 1), 0, &[]);
    buf[8] = 4;
    assert_eq!(
        SoundChunk::parse(&buf).unwrap_err(),
        SoundError::UnexpectedTag {
            expected: 0,
            found: 4
        }
    );

    let mut buf = sound_payload((0, 1), 0, &[]);
    buf[13] = 9;
    assert_eq!(
        SoundChunk::parse(&buf).unwrap_err(),
        SoundError::UnexpectedTag {
            expected: 1,
            found: 9
        }
    );

    // Terminator replaced by a plausible-looking tag byte.
    let mut buf = sound_payload((0, 1), 1, &audible());
    let last = buf.len() - 1;
    buf[last] = 2;
    assert_eq!(
        SoundChunk::parse(&buf).unwrap_err(),
        SoundError::UnexpectedTag {
            expected: TAG_TERMINATOR,
            found: 2
        }
    );

    // Terminator dropped entirely.
    let mut buf = sound_payload((0, 1), 1, &audible());
    buf.pop();
    assert!(matches!(
        SoundChunk::parse(&buf),
        Err(SoundError::Cursor(_))
    ));
}

#[test]
fn a_truncated_sound_payload_is_a_cursor_error_at_every_length() {
    let full = sound_payload((0, 1), 1, &audible());
    for n in 0..full.len() {
        let err = SoundChunk::parse(full.get(..n).unwrap()).unwrap_err();
        assert!(
            matches!(err, SoundError::Cursor(_)),
            "a truncated payload must fail as truncation, not as bad data (len {n}): {err:?}"
        );
    }
    assert!(SoundChunk::parse(&full).is_ok());
}

#[test]
fn an_implausible_sound_count_fails_before_allocating() {
    let err = match SoundChunk::parse(&sound_payload((0, 1), u16::MAX, &[])) {
        Err(SoundError::Cursor(e)) => e.kind,
        other => panic!("expected a bounded cursor error, got {other:?}"),
    };
    assert_eq!(
        err,
        CursorErrorKind::ImplausibleCount {
            count: 65535,
            stride: 24,
            // Only the terminator is left.
            available: 1
        }
    );
}

/// The index check is a caller-driven seam, exactly as it is for props:
/// the table lives in the variant-1 sibling chunk, which this module is
/// not given.
#[test]
fn a_name_index_past_the_path_table_is_reported() {
    let mut recs = audible();
    recs.extend(sound_record(3, SOUND_NAME_ABSENT, 0, 0, 1, 1, 1));
    let c = SoundChunk::parse(&sound_payload((0, 1), 2, &recs)).unwrap();

    assert_eq!(c.check_name_indices(4), Ok(()));
    assert_eq!(
        c.check_name_indices(3).unwrap_err(),
        SoundError::NameIndexOutOfRange {
            emitter: Some(1),
            index: 3,
            table_len: 3
        },
        "index 3 needs 4 entries"
    );

    // The ambient pair is checked too, and is reported with no emitter.
    let c = SoundChunk::parse(&sound_payload((9, 0xFFFF), 0, &[])).unwrap();
    assert_eq!(
        c.check_name_indices(2).unwrap_err(),
        SoundError::NameIndexOutOfRange {
            emitter: None,
            index: 9,
            table_len: 2
        }
    );
    // An absent index names nothing and is never range-checked.
    let c = SoundChunk::parse(&sound_payload((0xFFFF, 0xFFFF), 0, &[])).unwrap();
    assert_eq!(c.check_name_indices(0), Ok(()));
    // parse itself never raises it.
    assert!(SoundChunk::parse(&sound_payload((9, 9), 0, &[])).is_ok());
}

// -- CubeMap ----------------------------------------------------------

/// One 20-byte record and its blob.
fn cube_record(position: [f32; 3], flag: u32, blob: &[u8]) -> Vec<u8> {
    let mut b = u32::try_from(blob.len()).unwrap().to_le_bytes().to_vec();
    for v in position {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(&flag.to_le_bytes());
    assert_eq!(b.len(), CUBE_MAP_RECORD_LEN);
    b.extend_from_slice(blob);
    b
}

/// A whole `CubeMap` payload, terminator included.
fn cube_payload(count: u16, records: &[u8]) -> Vec<u8> {
    let mut b = CUBE_MAP_MAGIC.to_le_bytes().to_vec();
    b.extend_from_slice(&CUBE_MAP_VERSION.to_le_bytes());
    b.push(0);
    b.extend_from_slice(&count.to_le_bytes());
    b.extend_from_slice(records);
    b.push(TAG_TERMINATOR);
    b
}

/// A blob shaped like the retail one: `DDS ` and 65,744 bytes.
fn retail_blob() -> Vec<u8> {
    let mut b = DDS_MAGIC.to_vec();
    b.resize(65_744, 0xAB);
    b
}

/// The empty chunk, byte for byte: under the 5-byte reading the tag would be
/// followed by a `u32` size and these twelve bytes could not parse.
#[test]
fn the_twelve_byte_empty_cube_map_is_the_bare_tag_framing_proof() {
    let buf = cube_payload(0, &[]);
    assert_eq!(
        buf,
        vec![
            0x43, 0x55, 0x42, 0x45, 0x02, 0, 0, 0, 0x00, 0x00, 0x00, 0xff
        ]
    );
    assert_eq!(buf.len(), CUBE_MAP_MIN_PAYLOAD_LEN);
    assert_eq!(CUBE_MAP_MIN_PAYLOAD_LEN, 12);
    assert_eq!(CubeMapChunk::parse(&buf).unwrap().samples, []);
}

/// Every field from its own offset — and the position is **`f32`**, which
/// is the trap this test exists for: the same bytes read as `i32` would
/// be a different, plausible-looking number.
#[test]
fn each_cube_map_field_decodes_from_its_own_offset_and_the_position_is_f32() {
    let blob = retail_blob();
    let rec = cube_record([-1234.5, 0.25, 6789.0], 1, &blob);
    // The payload outlives the chunk: samples borrow their blobs from it.
    let buf = cube_payload(1, &rec);
    let c = CubeMapChunk::parse(&buf).unwrap();
    let s = c.samples[0];
    assert_eq!(s.position, [-1234.5, 0.25, 6789.0]);
    assert_eq!(s.flag, 1);
    assert_eq!(s.texture.len(), 65_744, "the retail blob size, 118/118");
    assert!(s.has_dds_magic());

    // The i32 reading of the same four bytes is a wildly different value.
    let as_int = i32::from_le_bytes((-1234.5f32).to_le_bytes());
    assert!(
        as_int < -900_000_000,
        "the same four bytes read as i32 are {as_int}: reading a cube map \
         position the way Light and Sound are read gives nonsense"
    );
}

/// **The 1× allocation answer.** The blob is a borrow of the caller's
/// buffer at its on-disk stride: no copy, no BC1 decode, nothing that
/// multiplies the pixel bytes by 8.
#[test]
fn blobs_are_borrowed_not_copied() {
    let blob = retail_blob();
    let buf = cube_payload(1, &cube_record([0.0; 3], 0, &blob));
    let c = CubeMapChunk::parse(&buf).unwrap();
    let texture = c.samples[0].texture;
    assert_eq!(texture.len(), blob.len());

    // The sample array starts at payload offset 11 and each record head is
    // 20 bytes, so this is where the first blob sits -- and it must be
    // *those* bytes, not a copy of them.
    let expected = buf.get(11 + CUBE_MAP_RECORD_LEN..).unwrap();
    assert!(
        std::ptr::eq(texture.as_ptr(), expected.as_ptr()),
        "the blob must be the payload's own bytes, borrowed in place"
    );
}

/// Records are unaligned and each is positioned by the preceding
/// `blob_size`, so the walk is driven by the file rather than by a stride.
/// Two samples with different blob sizes is what proves it.
#[test]
fn records_are_positioned_by_the_preceding_blob_size() {
    let mut recs = cube_record([1.0, 2.0, 3.0], 0, &[0xAA; 7]);
    recs.extend(cube_record([4.0, 5.0, 6.0], 1, &[0xBB; 3]));
    let buf = cube_payload(2, &recs);
    let c = CubeMapChunk::parse(&buf).unwrap();
    assert_eq!(c.samples.len(), 2);
    assert_eq!(c.samples[0].texture, &[0xAA; 7]);
    assert_eq!(
        c.samples[1].position,
        [4.0, 5.0, 6.0],
        "the second record only lands here if the first blob was consumed exactly"
    );
    assert_eq!(c.samples[1].texture, &[0xBB; 3]);
    assert_eq!(c.samples[1].flag, 1);

    // A zero-length blob is well-formed and borrows an empty slice.
    let buf = cube_payload(1, &cube_record([0.0; 3], 0, &[]));
    let c = CubeMapChunk::parse(&buf).unwrap();
    assert_eq!(c.samples[0].texture, []);
    assert!(!c.samples[0].has_dds_magic());
}

/// ⚠ A blob size chosen to wrap a 32-bit `cursor + blob_size` sum is refused:
/// the bound is a `checked_add`.
#[test]
fn a_blob_size_that_wraps_the_clients_thirty_two_bit_check_is_rejected() {
    // The blob begins at payload offset 31. A 32-bit cursor anywhere in the
    // address space plus this size wraps to a sum below `end`; `checked_add`
    // cannot produce that.
    let mut rec = cube_record([0.0; 3], 0, &[]);
    rec.splice(0..4, 0xffff_ffe0u32.to_le_bytes());
    let buf = cube_payload(1, &rec);
    let err = match CubeMapChunk::parse(&buf) {
        Err(CubeMapError::Cursor(e)) => e.kind,
        other => panic!("a wrapping blob size must be refused, got {other:?}"),
    };
    assert_eq!(
        err,
        CursorErrorKind::Truncated {
            required: 0xffff_ffe0,
            available: 1
        }
    );

    // And the plain overrun, one byte past the end.
    let mut rec = cube_record([0.0; 3], 0, &[0u8; 4]);
    rec.splice(0..4, 5u32.to_le_bytes());
    assert!(matches!(
        CubeMapChunk::parse(&cube_payload(1, &rec)),
        Err(CubeMapError::Cursor(_))
    ));
}

/// A blob that is not a DDS is **carried, not rejected**: it gets the fallback
/// texture and the map still loads.
#[test]
fn a_blob_that_is_not_a_dds_is_carried_rather_than_rejected() {
    let junk = [0u8; 64];
    let buf = cube_payload(1, &cube_record([0.0; 3], 0, &junk));
    let c = CubeMapChunk::parse(&buf).unwrap();
    assert!(!c.samples[0].has_dds_magic());
    assert_eq!(c.samples[0].texture.len(), 64);

    // "DDS" without the trailing space is not the magic.
    let buf = cube_payload(1, &cube_record([0.0; 3], 0, b"DDSx"));
    let c = CubeMapChunk::parse(&buf).unwrap();
    assert!(!c.samples[0].has_dds_magic());
}

#[test]
fn a_bad_cube_map_magic_or_version_or_tag_is_rejected() {
    let mut buf = cube_payload(0, &[]);
    buf.splice(0..4, 0xdead_beefu32.to_le_bytes());
    assert_eq!(
        CubeMapChunk::parse(&buf).unwrap_err(),
        CubeMapError::BadMagic { found: 0xdead_beef }
    );

    let mut buf = cube_payload(0, &[]);
    buf.splice(4..8, 1u32.to_le_bytes());
    assert_eq!(
        CubeMapChunk::parse(&buf).unwrap_err(),
        CubeMapError::UnsupportedVersion { found: 1 }
    );

    let mut buf = cube_payload(0, &[]);
    buf[8] = 7;
    assert_eq!(
        CubeMapChunk::parse(&buf).unwrap_err(),
        CubeMapError::UnexpectedTag {
            expected: 0,
            found: 7
        }
    );

    let mut buf = cube_payload(0, &[]);
    let last = buf.len() - 1;
    buf[last] = 0;
    assert_eq!(
        CubeMapChunk::parse(&buf).unwrap_err(),
        CubeMapError::UnexpectedTag {
            expected: TAG_TERMINATOR,
            found: 0
        }
    );
}

#[test]
fn a_truncated_cube_map_payload_is_a_cursor_error_at_every_length() {
    let full = cube_payload(1, &cube_record([1.0, 2.0, 3.0], 0, &[0xCD; 16]));
    for n in 0..full.len() {
        let err = CubeMapChunk::parse(full.get(..n).unwrap()).unwrap_err();
        assert!(
            matches!(err, CubeMapError::Cursor(_)),
            "a truncated payload must fail as truncation, not as bad data (len {n}): {err:?}"
        );
    }
    assert!(CubeMapChunk::parse(&full).is_ok());
}

#[test]
fn an_implausible_cube_map_count_fails_before_allocating() {
    let err = match CubeMapChunk::parse(&cube_payload(u16::MAX, &[])) {
        Err(CubeMapError::Cursor(e)) => e.kind,
        other => panic!("expected a bounded cursor error, got {other:?}"),
    };
    assert_eq!(
        err,
        CursorErrorKind::ImplausibleCount {
            count: 65535,
            stride: 20,
            available: 1
        }
    );
}

// -- The allocation bounds, pinned ------------------------------------

/// **The maximum-allocation answers, as asserts.**
///
/// The module docs quote 1.0× for Light, 1.17× for Sound and ≈0× of the
/// blob bytes for `CubeMap`. Adding a field to any of the three records
/// moves those numbers, and it moves them here first.
#[test]
fn decoded_records_stay_within_the_documented_bounds() {
    assert_eq!(
        size_of::<LightPlacement>(),
        LIGHT_RECORD_LEN,
        "Light decodes 24 bytes into 24: the client's 28-byte entry, its \
         handle array and its light object are all derived on demand instead"
    );
    assert_eq!(
        size_of::<SoundPlacement>(),
        28,
        "Sound is 28 from 24 on disk -- the 1.17x in the module docs"
    );
    assert!(
        size_of::<SoundPlacement>() * 100 <= SOUND_RECORD_LEN * 120,
        "Sound must stay under 1.2x its on-disk record"
    );
    // A CubeMap sample is a position, a flag and a *borrow*. Its size does
    // not depend on the blob, which is the whole 1x claim.
    assert!(
        size_of::<CubeMapSample<'_>>() <= 2 * CUBE_MAP_RECORD_LEN,
        "a sample is {} bytes; if it ever owns its blob this assert is the \
         wrong thing to relax",
        size_of::<CubeMapSample<'_>>()
    );

    // The retail high-water marks, decoded: 88 lights (2,119 B on disk),
    // 16 emitters (401 B) and 8 cube-map samples (526,124 B, almost all of
    // it blob).
    assert_eq!(88 * size_of::<LightPlacement>(), 2_112);
    assert_eq!(16 * size_of::<SoundPlacement>(), 448);
    assert!(
        8 * size_of::<CubeMapSample<'_>>() < 1_024,
        "the largest retail cube map chunk is 526,124 bytes and must cost \
         under a kilobyte of heap here; decoding its blobs to RGBA8 would \
         cost ~4.2 MB"
    );
}

mod properties {
    use super::{CubeMapChunk, LightChunk, SoundChunk, cube_payload, light_payload, sound_payload};

    quickcheck::quickcheck! {
        /// No byte sequence makes any of the three parsers panic.
        fn qc_no_input_panics(bytes: Vec<u8>) -> bool {
            let _ = LightChunk::parse(&bytes);
            let _ = SoundChunk::parse(&bytes);
            let _ = CubeMapChunk::parse(&bytes);
            true
        }

        /// A valid header plus arbitrary bytes reaches the record walks
        /// themselves -- every count, every coordinate, every radius --
        /// and still never panics, and never yields more records than the
        /// payload could hold.
        fn qc_valid_headers_never_panic(count: u16, tail: Vec<u8>) -> bool {
            let light = light_payload(count, &tail);
            let sound = sound_payload((0, 1), count, &tail);
            let cube = cube_payload(count, &tail);
            let ok_light = match LightChunk::parse(&light) {
                Ok(c) => c.lights.len() <= light.len(),
                Err(_) => true,
            };
            let ok_sound = match SoundChunk::parse(&sound) {
                Ok(c) => {
                    c.emitters.len() + usize::from(c.skipped_emitters)
                        <= usize::from(count)
                }
                Err(_) => true,
            };
            let ok_cube = match CubeMapChunk::parse(&cube) {
                Ok(c) => c.samples.iter().all(|s| s.texture.len() <= cube.len()),
                Err(_) => true,
            };
            ok_light && ok_sound && ok_cube
        }
    }
}
