// Test scaffolding only. The exact float comparisons assert that authored
// values survive the parse bit for bit, where an epsilon would defeat the
// test; the `as f32` casts build synthetic coordinates from loop indices;
// and the plain arithmetic is fixture construction over known-small
// constants, where the checked forms the parser itself uses would only
// obscure what the fixture is.
#![allow(
    clippy::float_cmp,
    clippy::cast_precision_loss,
    clippy::arithmetic_side_effects,
    clippy::integer_division
)]

use super::{
    FileId, MIN_PAYLOAD_LEN, NOISE_TABLE_DECODED_BYTES, NOISE_TEXTURE_COUNT,
    PATH_TABLE_SIGNATURE_A, PATH_TABLE_SIGNATURE_B, PATH_TABLE_VERSION, SHORE_MAGIC, SHORE_VERSION,
    ShoreChunk, ShoreError, TAG_TERMINATOR, WATER_DEFAULT_HIGH_DETAIL, WATER_PAYLOAD_LEN,
    WATER_VERSION, WaterChunk, WaterError, WaterHeader,
};

// -- fixtures ----------------------------------------------------------

/// Encodes a `.dat` file id back into the `(n0, n1)` pair the table holds.
/// The inverse of [`FileId::from_encoded_pair`], used only to build
/// fixtures from real ids.
pub(crate) fn encode(id: u32) -> (u16, u16) {
    let v = id + 0x00ff_00ff;
    let mut n1 = v / 0xff00;
    let mut n0 = v - n1 * 0xff00;
    if n0 <= 0xff {
        n1 -= 1;
        n0 += 0xff00;
    }
    (u16::try_from(n0).unwrap(), u16::try_from(n1).unwrap())
}

/// A path-load table over the given ids.
pub(crate) fn path_table(ids: &[u32]) -> Vec<u8> {
    table_with(PATH_TABLE_SIGNATURE_A, PATH_TABLE_VERSION, ids)
}

/// [`path_table`] under the given signature and version.
pub(crate) fn table_with(signature: u32, version: u8, ids: &[u32]) -> Vec<u8> {
    let mut b = signature.to_le_bytes().to_vec();
    b.push(version);
    for &id in ids {
        let (n0, n1) = encode(id);
        b.extend_from_slice(&n0.to_le_bytes());
        b.extend_from_slice(&n1.to_le_bytes());
        b.extend_from_slice(&0u16.to_le_bytes());
    }
    b
}

/// The 32 noise ids every retail map carries: 10052 … 10114 step 2.
fn retail_noise_ids() -> Vec<u32> {
    (0..NOISE_TEXTURE_COUNT)
        .map(|i| 10_052 + u32::try_from(i).unwrap() * 2)
        .collect()
}

/// The retail noise table: 197 bytes, identical in every map.
fn retail_noise_table() -> Vec<u8> {
    path_table(&retail_noise_ids())
}

/// A five-byte water data payload.
fn water_payload(version: u32, flag: u8) -> Vec<u8> {
    let mut b = version.to_le_bytes().to_vec();
    b.push(flag);
    b
}

/// One `24 + 8n` shore chain record.
fn chain(
    flags: u32,
    land_z: f32,
    alpha: f32,
    foam_rate: f32,
    points: &[[f32; 2]],
    texture: u32,
) -> Vec<u8> {
    let mut b = flags.to_le_bytes().to_vec();
    b.extend_from_slice(&land_z.to_le_bytes());
    b.extend_from_slice(&alpha.to_le_bytes());
    b.extend_from_slice(&foam_rate.to_le_bytes());
    b.extend_from_slice(&u32::try_from(points.len()).unwrap().to_le_bytes());
    for p in points {
        b.extend_from_slice(&p[0].to_le_bytes());
        b.extend_from_slice(&p[1].to_le_bytes());
    }
    b.extend_from_slice(&texture.to_le_bytes());
    b
}

/// A whole shore payload: header, `count` chains, terminator.
fn shore_payload(count: u32, chains: &[u8]) -> Vec<u8> {
    let mut b = SHORE_MAGIC.to_le_bytes().to_vec();
    b.extend_from_slice(&SHORE_VERSION.to_le_bytes());
    b.extend_from_slice(&count.to_le_bytes());
    b.extend_from_slice(chains);
    b.push(TAG_TERMINATOR);
    b.extend_from_slice(&0u32.to_le_bytes());
    b
}

/// One well-formed chain and the single-entry foam table it indexes.
fn one_chain_payload() -> Vec<u8> {
    shore_payload(1, &chain(0, -12.0, 0.5, 0.1, &[[1.0, 2.0], [3.0, 4.0]], 0))
}

// -- Water: the data payload ------------------------------------------

/// The loader maps any non-zero flag byte onto 1; only `0` means "off".
#[test]
fn the_flag_byte_selects_high_detail_reflection() {
    let table = retail_noise_table();
    assert_eq!(water_payload(WATER_VERSION, 0).len(), WATER_PAYLOAD_LEN);
    // 7 is outside the asserted domain.
    for (flag, high) in [(0, false), (1, true), (7, true)] {
        let w = WaterChunk::parse(&water_payload(WATER_VERSION, flag), &table).unwrap();
        assert_eq!(w.header, WaterHeader::Read, "flag {flag}");
        assert_eq!(w.high_detail_reflection, high, "flag {flag}");
    }
}

/// An empty payload is well-formed and defaults to `true` -- not `false`,
/// which is the reading a `Default` impl would invite.
#[test]
fn an_empty_data_payload_defaults_to_high_detail() {
    let w = WaterChunk::parse(&[], &retail_noise_table()).unwrap();
    assert_eq!(w.header, WaterHeader::Empty);
    assert_eq!(w.high_detail_reflection, WATER_DEFAULT_HIGH_DETAIL);
    assert!(w.high_detail_reflection);
}

/// The first of the two deliberate choices, from the other side: these are
/// ignored, but the state is *named*.
#[test]
fn a_short_data_payload_is_ignored_and_named_not_rejected() {
    let table = retail_noise_table();
    for len in 1_usize..=4 {
        // A prefix of a *well-formed* payload, so that at `len == 4` the
        // version reads as 1 and it is the length-under-5 guard that fires --
        // not the version test.
        let payload = &water_payload(WATER_VERSION, 0)[..len];
        let w = WaterChunk::parse(payload, &table).unwrap();
        assert_eq!(
            w.header,
            WaterHeader::IgnoredShort {
                len: u8::try_from(len).unwrap()
            },
            "len = {len}"
        );
        assert!(w.high_detail_reflection, "len = {len}");
    }
}

#[test]
fn an_unknown_data_version_is_ignored_and_named_not_rejected() {
    let table = retail_noise_table();
    let w = WaterChunk::parse(&water_payload(2, 0), &table).unwrap();
    assert_eq!(w.header, WaterHeader::IgnoredVersion { found: 2 });
    assert!(
        w.high_detail_reflection,
        "the flag must keep the constructor default when the header is ignored"
    );
}

#[test]
fn trailing_bytes_after_the_flag_are_ignored() {
    let mut payload = water_payload(WATER_VERSION, 1);
    payload.extend_from_slice(&[0xde, 0xad, 0xbe, 0xef]);
    let w = WaterChunk::parse(&payload, &retail_noise_table()).unwrap();
    assert_eq!(w.header, WaterHeader::Read);
    assert!(w.high_detail_reflection);
}

// -- Water: the noise table -------------------------------------------

/// The whole point of decoding to ids rather than `String`s: the decoded
/// table is a fixed 128 bytes, inline, with no heap behind it.
#[test]
fn the_decoded_noise_table_is_a_fixed_one_hundred_and_twenty_eight_bytes() {
    assert_eq!(NOISE_TABLE_DECODED_BYTES, 128);
    assert_eq!(size_of::<[FileId; NOISE_TEXTURE_COUNT]>(), 128);
}

/// The retail run, decoded through the real arithmetic rather than asserted
/// against itself.
#[test]
fn the_thirty_two_noise_names_decode_to_the_retail_id_run() {
    let w = WaterChunk::parse(&water_payload(WATER_VERSION, 0), &retail_noise_table()).unwrap();
    let ids: Vec<u32> = w.noise_textures.iter().map(|f| f.get()).collect();
    assert_eq!(ids, retail_noise_ids());
    assert_eq!(ids.first().copied(), Some(10_052));
    assert_eq!(ids.last().copied(), Some(10_114));
}

/// The retail encoding: `n1 = 0x0100`, `n0 = 0x2843` stepping by 2. Pins the
/// pair arithmetic against literal numbers rather than against `encode`.
#[test]
fn the_first_retail_noise_pair_decodes_to_the_first_id() {
    assert_eq!(encode(10_052), (0x2843, 0x0100));
    assert_eq!(
        FileId::from_encoded_pair(0x2843, 0x0100).map(FileId::get),
        Some(10_052)
    );
    assert_eq!(
        FileId::from_encoded_pair(0x2881, 0x0100).map(FileId::get),
        Some(10_114)
    );
}

#[test]
fn a_noise_table_with_fewer_than_thirty_two_names_is_rejected() {
    let table = path_table(&retail_noise_ids()[..31]);
    assert_eq!(
        WaterChunk::parse(&water_payload(WATER_VERSION, 0), &table).unwrap_err(),
        WaterError::TooFewNoiseTextures { found: 31 }
    );
}

/// Exactly 32 are read, so extras are ignored rather than being evidence of a
/// desync.
#[test]
fn a_noise_table_with_more_than_thirty_two_names_keeps_the_first_thirty_two() {
    let mut ids = retail_noise_ids();
    ids.push(99_999);
    let w = WaterChunk::parse(&water_payload(WATER_VERSION, 0), &path_table(&ids)).unwrap();
    assert_eq!(w.noise_textures[31].get(), 10_114);
}

#[test]
fn a_bad_noise_table_signature_is_rejected() {
    let mut table = retail_noise_table();
    table.splice(..4, 0xdead_beef_u32.to_le_bytes());
    assert_eq!(
        WaterChunk::parse(&water_payload(WATER_VERSION, 0), &table).unwrap_err(),
        WaterError::BadNoiseTableSignature { found: 0xdead_beef }
    );
}

/// Two signatures are accepted. Retail uses only the first, but the second
/// must not be a parse failure.
#[test]
fn the_second_accepted_signature_is_also_accepted() {
    let mut table = retail_noise_table();
    table.splice(..4, PATH_TABLE_SIGNATURE_B.to_le_bytes());
    let w = WaterChunk::parse(&water_payload(WATER_VERSION, 0), &table).unwrap();
    assert_eq!(w.noise_textures[0].get(), 10_052);
}

#[test]
fn a_bad_noise_table_version_is_rejected() {
    let mut table = retail_noise_table();
    table[4] = 2;
    assert_eq!(
        WaterChunk::parse(&water_payload(WATER_VERSION, 0), &table).unwrap_err(),
        WaterError::BadNoiseTableVersion { found: 2 }
    );
}

#[test]
fn a_truncated_noise_table_is_a_cursor_error() {
    let mut table = retail_noise_table();
    // Cut inside the last name, so the walk runs off looking for its NUL.
    table.truncate(table.len() - 2);
    assert!(matches!(
        WaterChunk::parse(&water_payload(WATER_VERSION, 0), &table).unwrap_err(),
        WaterError::Cursor(_)
    ));
    // And a table too short to hold even the header.
    assert!(matches!(
        WaterChunk::parse(&water_payload(WATER_VERSION, 0), &[0x30, 0x98]).unwrap_err(),
        WaterError::Cursor(_)
    ));
}

/// These tables hold encoded pairs and nothing else, so a name of any
/// other width means the entry is not what this parser models.
#[test]
fn a_noise_name_that_is_not_a_two_unit_pair_is_rejected() {
    // A one-unit name in slot 0.
    let mut table = PATH_TABLE_SIGNATURE_A.to_le_bytes().to_vec();
    table.push(PATH_TABLE_VERSION);
    table.extend_from_slice(&0x2843_u16.to_le_bytes());
    table.extend_from_slice(&0u16.to_le_bytes());
    assert_eq!(
        WaterChunk::parse(&[], &table).unwrap_err(),
        WaterError::NoiseNameNotEncodedPair { index: 0, units: 1 }
    );

    // A four-unit name: the reported width is the real one.
    let mut table = PATH_TABLE_SIGNATURE_A.to_le_bytes().to_vec();
    table.push(PATH_TABLE_VERSION);
    for unit in [0x2843_u16, 0x0100, 0x0041, 0x0042] {
        table.extend_from_slice(&unit.to_le_bytes());
    }
    table.extend_from_slice(&0u16.to_le_bytes());
    assert_eq!(
        WaterChunk::parse(&[], &table).unwrap_err(),
        WaterError::NoiseNameNotEncodedPair { index: 0, units: 4 }
    );
}

/// `n0 > 0xff && n1 > 0xff` is the path-to-id conversion's own validity rule,
/// applied before the arithmetic rather than after it.
#[test]
fn a_pair_below_the_encoding_floor_is_rejected() {
    assert_eq!(FileId::from_encoded_pair(0x00ff, 0x0100), None);
    assert_eq!(FileId::from_encoded_pair(0x0100, 0x00ff), None);
    assert_eq!(FileId::from_encoded_pair(0, 0), None);
    assert!(FileId::from_encoded_pair(0x0100, 0x0100).is_some());

    let mut table = PATH_TABLE_SIGNATURE_A.to_le_bytes().to_vec();
    table.push(PATH_TABLE_VERSION);
    table.extend_from_slice(&0x0042_u16.to_le_bytes());
    table.extend_from_slice(&0x0100_u16.to_le_bytes());
    table.extend_from_slice(&0u16.to_le_bytes());
    assert_eq!(
        WaterChunk::parse(&[], &table).unwrap_err(),
        WaterError::UnencodableNoiseName {
            index: 0,
            n0: 0x0042,
            n1: 0x0100
        }
    );
}

/// No prefix of a well-formed input may panic. Covers both arguments.
#[test]
fn no_truncation_of_a_water_input_panics() {
    let payload = water_payload(WATER_VERSION, 1);
    let table = retail_noise_table();
    for n in 0..=payload.len() {
        let _ = WaterChunk::parse(&payload[..n], &table);
    }
    for n in 0..=table.len() {
        let _ = WaterChunk::parse(&payload, &table[..n]);
    }
}

// -- Shore: shape ------------------------------------------------------

/// Many retail maps ship exactly this: 17 bytes and no chains.
#[test]
fn the_smallest_shore_payload_is_seventeen_bytes_and_carries_no_chains() {
    let payload = shore_payload(0, &[]);
    assert_eq!(payload.len(), MIN_PAYLOAD_LEN);
    assert_eq!(MIN_PAYLOAD_LEN, 17);

    let s = ShoreChunk::parse(&payload, None).unwrap();
    assert_eq!(s.chains, []);
    assert_eq!(s.foam_textures, []);
    assert_eq!(
        s.consumed_bytes,
        payload.len(),
        "retail payloads are consumed exactly"
    );
}

/// The magic must be the byte run `52 4f 48 53`, not the string "SHOR".
#[test]
fn the_magic_is_the_byte_run_five_two_four_f_four_eight_five_three() {
    let payload = shore_payload(0, &[]);
    assert_eq!(&payload[..4], &[0x52, 0x4f, 0x48, 0x53]);
    assert_eq!(SHORE_MAGIC, 0x5348_4f52);
}

#[test]
fn a_single_chain_decodes_every_field() {
    let payload = one_chain_payload();
    let s = ShoreChunk::parse(&payload, Some(&path_table(&[35_826]))).unwrap();
    assert_eq!(s.chains.len(), 1);
    let c = &s.chains[0];
    assert!(!c.closed);
    assert_eq!(c.land_z, -12.0);
    assert_eq!(c.alpha, 0.5);
    assert_eq!(c.foam_rate, 0.1);
    assert_eq!(c.texture, 0);
    assert_eq!(c.point_count(), 2);
    assert_eq!(s.consumed_bytes, payload.len());
}

#[test]
fn two_chains_are_read_back_to_back() {
    let mut recs = chain(1, -1.0, 0.25, 0.0, &[[0.0, 0.0], [1.0, 1.0]], 0);
    recs.extend(chain(0, -2.0, 1.0, 0.21, &[[5.0, 5.0]], 1));
    let payload = shore_payload(2, &recs);
    let s = ShoreChunk::parse(&payload, Some(&path_table(&[35_826, 36_979]))).unwrap();
    assert_eq!(s.chains.len(), 2);
    assert!(s.chains[0].closed);
    assert_eq!(s.chains[0].point_count(), 2);
    assert!(!s.chains[1].closed);
    assert_eq!(s.chains[1].texture, 1);
    assert_eq!(s.chains[1].point(0), Some([5.0, 5.0]));
}

/// Only `flags & 1` is kept; the other 31 bits are discarded.
#[test]
fn only_bit_zero_of_flags_survives() {
    let table = path_table(&[35_826]);
    for (flags, expected) in [
        (0_u32, false),
        (1, true),
        (0xffff_fffe, false),
        (0xffff_ffff, true),
    ] {
        let recs = chain(flags, 0.0, 1.0, 0.0, &[[0.0, 0.0]], 0);
        let payload = shore_payload(1, &recs);
        let s = ShoreChunk::parse(&payload, Some(&table)).unwrap();
        assert_eq!(s.chains[0].closed, expected, "flags = {flags:#010x}");
    }
}

#[test]
fn points_are_read_back_in_file_order() {
    let pts = [[1.0, 2.0], [-3.5, 4.25], [36_252.0, -36_864.0]];
    let recs = chain(0, 0.0, 1.0, 0.0, &pts, 0);
    let payload = shore_payload(1, &recs);
    let s = ShoreChunk::parse(&payload, Some(&path_table(&[35_826]))).unwrap();
    let c = &s.chains[0];
    assert_eq!(c.point_count(), 3);
    assert_eq!(c.point(0), Some([1.0, 2.0]));
    assert_eq!(c.point(2), Some([36_252.0, -36_864.0]));
    assert_eq!(c.point(3), None);
    assert_eq!(c.points().collect::<Vec<_>>(), pts.to_vec());
}

/// The bounding box has no on-disk counterpart; it is a pass over the points,
/// and modelling it as a method is what keeps it out of the file layout.
#[test]
fn the_bounding_box_is_computed_not_stored() {
    let pts = [[1.0, 9.0], [-3.0, 2.0], [7.0, 4.0]];
    let recs = chain(0, 0.0, 1.0, 0.0, &pts, 0);
    let payload = shore_payload(1, &recs);
    let s = ShoreChunk::parse(&payload, Some(&path_table(&[35_826]))).unwrap();
    assert_eq!(s.chains[0].bounds(), [-3.0, 2.0, 7.0, 9.0]);
}

/// The retail foam ids, round-tripped through the real decode.
#[test]
fn the_seven_retail_foam_ids_decode() {
    let ids = [35_826_u32, 36_979, 36_980, 37_117, 43_411, 97_772, 125_182];
    let payload = shore_payload(0, &[]);
    let s = ShoreChunk::parse(&payload, Some(&path_table(&ids))).unwrap();
    assert_eq!(
        s.foam_textures.iter().map(|f| f.get()).collect::<Vec<_>>(),
        ids.to_vec()
    );
}

// -- Shore: rejection --------------------------------------------------

#[test]
fn a_bad_shore_magic_is_rejected() {
    let mut payload = shore_payload(0, &[]);
    payload.splice(..4, 0xdead_beef_u32.to_le_bytes());
    assert_eq!(
        ShoreChunk::parse(&payload, None).unwrap_err(),
        ShoreError::BadMagic { found: 0xdead_beef }
    );
}

#[test]
fn an_unknown_shore_version_is_rejected() {
    let mut payload = shore_payload(0, &[]);
    payload.splice(4..8, 2u32.to_le_bytes());
    assert_eq!(
        ShoreChunk::parse(&payload, None).unwrap_err(),
        ShoreError::UnsupportedVersion { found: 2 }
    );
}

/// The `[0, 1]` check fails the whole chunk rather than the chain.
#[test]
fn an_alpha_outside_the_unit_interval_fails_the_whole_chunk() {
    let table = path_table(&[35_826]);
    for bad in [-0.001_f32, 1.001, f32::INFINITY] {
        let recs = chain(0, 0.0, bad, 0.0, &[[0.0, 0.0]], 0);
        assert_eq!(
            ShoreChunk::parse(&shore_payload(1, &recs), Some(&table)).unwrap_err(),
            ShoreError::AlphaOutOfRange {
                index: 0,
                found: bad
            },
            "alpha = {bad}"
        );
    }
    // NaN fails the ordered compare too, and cannot be compared by value.
    let recs = chain(0, 0.0, f32::NAN, 0.0, &[[0.0, 0.0]], 0);
    assert!(matches!(
        ShoreChunk::parse(&shore_payload(1, &recs), Some(&table)).unwrap_err(),
        ShoreError::AlphaOutOfRange { index: 0, found } if found.is_nan()
    ));
    // The endpoints are inside.
    for good in [0.0_f32, 1.0] {
        let recs = chain(0, 0.0, good, 0.0, &[[0.0, 0.0]], 0);
        assert!(ShoreChunk::parse(&shore_payload(1, &recs), Some(&table)).is_ok());
    }
}

/// `n = 0` is refused, and it is the reason [`MIN_CHAIN_LEN`] can be 32 rather
/// than 24.
///
/// The trailing slack is load-bearing: a zero-point record is only 24
/// bytes, so on a payload sized exactly around it the *allocation* guard
/// fires first (see the companion test below) and the record is never
/// reached. The slack takes that guard out of the way so this test
/// exercises the rule it is named for.
#[test]
fn a_chain_with_zero_points_is_rejected() {
    let recs = chain(0, 0.0, 1.0, 0.0, &[], 0);
    let mut payload = shore_payload(1, &recs);
    payload.extend_from_slice(&[0u8; 16]);
    assert_eq!(
        ShoreChunk::parse(&payload, Some(&path_table(&[35_826]))).unwrap_err(),
        ShoreError::EmptyChain { index: 0 }
    );
}

/// The structural bound is checked before the records are, so a payload
/// that cannot hold `chain_count` minimum-size chains is refused without
/// reading one -- which is the whole mechanism that keeps a `u32`
/// `chain_count` from sizing anything.
#[test]
fn a_count_the_payload_cannot_hold_is_refused_before_any_record_is_read() {
    let recs = chain(0, 0.0, 1.0, 0.0, &[], 0);
    let payload = shore_payload(1, &recs);
    assert!(matches!(
        ShoreChunk::parse(&payload, Some(&path_table(&[35_826]))).unwrap_err(),
        ShoreError::Cursor(_)
    ));
}

/// The range check, as a `Result`.
#[test]
fn a_texture_index_past_the_foam_table_is_rejected() {
    let recs = chain(0, 0.0, 1.0, 0.0, &[[0.0, 0.0]], 2);
    assert_eq!(
        ShoreChunk::parse(
            &shore_payload(1, &recs),
            Some(&path_table(&[35_826, 36_979]))
        )
        .unwrap_err(),
        ShoreError::TextureIndexOutOfRange {
            index: 0,
            texture: 2,
            len: 2
        }
    );
}

/// Retail has the table exactly when there are chains, so a chain with no
/// table is a malformed map, and the same range check catches it.
#[test]
fn an_absent_foam_table_puts_every_chain_out_of_range() {
    let recs = chain(0, 0.0, 1.0, 0.0, &[[0.0, 0.0]], 0);
    assert_eq!(
        ShoreChunk::parse(&shore_payload(1, &recs), None).unwrap_err(),
        ShoreError::TextureIndexOutOfRange {
            index: 0,
            texture: 0,
            len: 0
        }
    );
}

/// The second deliberate choice: a truncated chain is an error.
#[test]
fn a_truncated_chain_is_a_cursor_error_where_the_client_null_derefs() {
    let mut payload = one_chain_payload();
    payload.truncate(payload.len() - 9);
    assert!(matches!(
        ShoreChunk::parse(&payload, Some(&path_table(&[35_826]))).unwrap_err(),
        ShoreError::Cursor(_)
    ));
}

/// The 192 GiB question, from the parser's side: an uncapped `u32` must be
/// refused against the payload before it can size anything.
#[test]
fn an_implausible_chain_count_fails_before_allocating() {
    for count in [0xffff_ffff_u32, 0x1000_0000, 1] {
        let err = ShoreChunk::parse(&shore_payload(count, &[]), None).unwrap_err();
        assert!(
            matches!(err, ShoreError::Cursor(_)),
            "count = {count}: {err:?}"
        );
    }
}

/// `point_count * 8` as a 32-bit multiply wraps; `0x2000_0000` is the value
/// that wraps it to zero.
#[test]
fn an_implausible_point_count_fails_before_allocating() {
    let table = path_table(&[35_826]);
    for count in [0x2000_0000_u32, 0xffff_ffff, 0x0001_0000] {
        let mut recs = 0u32.to_le_bytes().to_vec();
        recs.extend_from_slice(&0f32.to_le_bytes());
        recs.extend_from_slice(&1f32.to_le_bytes());
        recs.extend_from_slice(&0f32.to_le_bytes());
        recs.extend_from_slice(&count.to_le_bytes());
        let payload = shore_payload(1, &recs);
        let err = ShoreChunk::parse(&payload, Some(&table)).unwrap_err();
        assert!(
            matches!(err, ShoreError::Cursor(_)),
            "count = {count:#010x}: {err:?}"
        );
    }
}

#[test]
fn a_missing_terminator_is_rejected() {
    let mut payload = SHORE_MAGIC.to_le_bytes().to_vec();
    payload.extend_from_slice(&SHORE_VERSION.to_le_bytes());
    payload.extend_from_slice(&0u32.to_le_bytes());
    payload.push(7);
    payload.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(
        ShoreChunk::parse(&payload, None).unwrap_err(),
        ShoreError::MissingTerminator { tag: 7 }
    );
}

/// The terminator's declared size is bounds-checked, never trusted.
#[test]
fn the_terminator_declared_size_is_bounds_checked() {
    let mut payload = SHORE_MAGIC.to_le_bytes().to_vec();
    payload.extend_from_slice(&SHORE_VERSION.to_le_bytes());
    payload.extend_from_slice(&0u32.to_le_bytes());
    payload.push(TAG_TERMINATOR);
    payload.extend_from_slice(&0xffff_ffffu32.to_le_bytes());
    assert!(matches!(
        ShoreChunk::parse(&payload, None).unwrap_err(),
        ShoreError::Cursor(_)
    ));
}

/// Bytes after the terminator are ignored, and `consumed_bytes` is how a
/// caller can tell.
#[test]
fn bytes_after_the_terminator_are_ignored_and_reported() {
    let mut payload = shore_payload(0, &[]);
    let consumed = payload.len();
    payload.extend_from_slice(&[0xaa; 16]);
    let s = ShoreChunk::parse(&payload, None).unwrap();
    assert_eq!(s.consumed_bytes, consumed);
    assert!(s.consumed_bytes < payload.len());
}

#[test]
fn a_malformed_foam_table_is_rejected() {
    let payload = shore_payload(0, &[]);
    let mut table = path_table(&[35_826]);
    table.splice(..4, 0xdead_beef_u32.to_le_bytes());
    assert_eq!(
        ShoreChunk::parse(&payload, Some(&table)).unwrap_err(),
        ShoreError::BadFoamTableSignature { found: 0xdead_beef }
    );

    let mut table = path_table(&[35_826]);
    table[4] = 9;
    assert_eq!(
        ShoreChunk::parse(&payload, Some(&table)).unwrap_err(),
        ShoreError::BadFoamTableVersion { found: 9 }
    );
}

/// No prefix of a well-formed input may panic. Covers both arguments.
#[test]
fn no_truncation_of_a_shore_input_panics() {
    let payload = one_chain_payload();
    let table = path_table(&[35_826]);
    for n in 0..=payload.len() {
        let _ = ShoreChunk::parse(&payload[..n], Some(&table));
    }
    for n in 0..=table.len() {
        let _ = ShoreChunk::parse(&payload, Some(&table[..n]));
    }
}

/// Every single-byte corruption must decode or fail, never panic.
#[test]
fn no_single_byte_corruption_of_a_shore_payload_panics() {
    let base = one_chain_payload();
    let table = path_table(&[35_826]);
    for i in 0..base.len() {
        for bit in 0..8_u32 {
            let mut payload = base.clone();
            payload[i] ^= 1u8 << bit;
            let _ = ShoreChunk::parse(&payload, Some(&table));
        }
    }
}
