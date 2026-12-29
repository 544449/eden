use eden_core::CursorErrorKind;

use super::{
    CLOUD_RECORD_LEN, CloudRecord, EFFECT_RECORD_LEN, ENV_MAGIC, EnvError, EnvTag,
    EnvironmentChunk, GLOBAL_RECORD_LEN, HAZE_RECORD_LEN, LIGHT_RECORD_LEN, MIN_PAYLOAD_LEN,
    SKY_RECORD_LEN_V0, SKY_RECORD_LEN_V1, SOUND_RECORD_LEN, SUBCHUNK_HEADER_LEN, Selectors,
    SkyRecord, StringIndex, WATER_RECORD_LEN, WIND_RECORD_LEN, ZONE_RECORD_LEN, ZoneRecord,
};

/// Bit-exact float comparison.
///
/// Every scale in this module is a power of two applied to an integer
/// that fits in an `f32` mantissa, so each decode is *exactly* the expected
/// value — not merely close to it. Comparing bit patterns
/// says so, and it is the convention `eden-compat`'s table tests already use.
/// A tolerance here would let a scale constant that is wrong by one ulp
/// pass unnoticed.
#[track_caller]
fn eq_bits(actual: f32, expected: f32, what: &str) {
    assert_eq!(
        actual.to_bits(),
        expected.to_bits(),
        "{what}: {actual} (bits {:#010x}) != {expected} (bits {:#010x})",
        actual.to_bits(),
        expected.to_bits()
    );
}

/// Builds a counted sub-chunk in the file's real framing: the bare tag
/// byte, then the `u16` count, then the record bytes.
///
/// **There is no size field.** The header is one byte wide because this
/// container is read at stage 1 — see the module docs.
fn counted(tag: u8, count: u16, records: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(records);
    out
}

/// The defaults sub-chunk (tag 8): a tag byte and the 17-byte record. It
/// carries no count, and like every other sub-chunk here, no size.
fn defaults_subchunk(selectors: [u16; 8], sun_angle: u8) -> Vec<u8> {
    let mut out = vec![8u8];
    for s in selectors {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out.push(sun_angle);
    assert_eq!(out.len(), SUBCHUNK_HEADER_LEN + GLOBAL_RECORD_LEN);
    out
}

/// A payload with a single all-zero record in each of the eight arrays but the
/// ones `arrays` gives as `(tag, count, records)`, the defaults selecting
/// `selectors`, and the given zone records.
///
/// Those eight cannot be empty: the defaults record names an index in all of
/// them and all eight are range-checked, so record 0 must exist everywhere.
/// Only the zone array may be empty.
fn env_payload(
    version: u32,
    arrays: &[(u8, u16, &[u8])],
    selectors: [u16; 8],
    zones: &[u8],
    zone_count: u16,
) -> Vec<u8> {
    let lens = [
        CLOUD_RECORD_LEN,
        EFFECT_RECORD_LEN,
        HAZE_RECORD_LEN,
        LIGHT_RECORD_LEN,
        SOUND_RECORD_LEN,
        SKY_RECORD_LEN_V0,
        WATER_RECORD_LEN,
        WIND_RECORD_LEN,
    ];
    let mut buf = ENV_MAGIC.to_le_bytes().to_vec();
    buf.extend_from_slice(&version.to_le_bytes());
    for (tag, len) in (0u8..).zip(lens) {
        match arrays.iter().find(|(given, ..)| *given == tag) {
            Some(&(_, count, records)) => buf.extend(counted(tag, count, records)),
            None => buf.extend(counted(tag, 1, &vec![0u8; len])),
        }
    }
    buf.extend(defaults_subchunk(selectors, 0));
    buf.extend(counted(9, zone_count, zones));
    buf
}

/// A payload carrying the given sky and zone records.
fn payload(version: u32, skies: &[u8], sky_count: u16, zones: &[u8], zone_count: u16) -> Vec<u8> {
    let skies = [(5, sky_count, skies)];
    env_payload(version, &skies, [0; 8], zones, zone_count)
}

/// A payload whose sky array holds exactly `sky_records`.
fn with_skies(version: u32, sky_records: &[u8], count: u16) -> Vec<u8> {
    payload(version, sky_records, count, &[], 0)
}

/// A payload whose **light** array holds exactly `light_records`, with a
/// single zone selecting light `zone_light`.
fn with_lights(light_records: &[u8], count: u16, zone_light: u16) -> Vec<u8> {
    let mut zone = Vec::new();
    for s in [0u16, 0, 0, zone_light, 0, 0, 0, 0] {
        zone.extend_from_slice(&s.to_le_bytes());
    }
    zone.extend_from_slice(&[0u8; 16]); // centre x/y, inner/outer radius
    assert_eq!(zone.len(), ZONE_RECORD_LEN);
    let lights = [(3, count, light_records)];
    env_payload(0x0000_0010, &lights, [0; 8], &zone, 1)
}

/// The smallest payload the format admits.
fn minimal() -> Vec<u8> {
    with_skies(0x0000_0010, &[0u8; SKY_RECORD_LEN_V0], 1)
}

#[test]
fn minimum_valid_input_is_exactly_the_documented_length() {
    let buf = minimal();
    assert_eq!(
        buf.len(),
        MIN_PAYLOAD_LEN,
        "MIN_PAYLOAD_LEN must equal the smallest payload the format admits"
    );
    // Derived: 8 header + 8 * (1 tag + 2 count) + 121 bytes of one record
    // each (10 + 6 + 19 + 8 + 2 + 15 + 57 + 4) + (1 + 17) defaults
    // + (1 + 2) empty zones = 174. The literal is pinned so a framing
    // regression cannot quietly move the floor along with the constant.
    assert_eq!(MIN_PAYLOAD_LEN, 174);
    // The smallest retail Environment payload. A floor above this rejects a
    // real map.
    const {
        assert!(
            MIN_PAYLOAD_LEN <= 178,
            "the smallest retail payload is 178 bytes and must remain admissible"
        );
    }
    let env = EnvironmentChunk::parse(&buf).unwrap();
    assert_eq!(env.version, 0x10);
    assert_eq!(
        env.skies.len(),
        1,
        "record 0 is the neutral slot, not absence"
    );
    assert_eq!(env.clouds.len(), 1);
    assert!(env.zones.is_empty(), "only the zone array may be empty");
    assert!(!env.has_sky_haze_bias());
    // Every selector is 0 and every array holds exactly that one record,
    // so the defaults validate -- while an empty array would not.
    assert_eq!(env.defaults.selectors.flags(), 0);
}

/// The 15-byte sky record, field by field.
///
/// The values are chosen so a transposed field cannot pass: every scalar
/// decodes to a different number, and the four string indices are 1, 2, 3
/// and 4 in *record* order — ramp, cloud0, cloud1, **sun** — which is not
/// the order the decoded struct lists them in.
#[test]
fn sky_record_v0_decodes_each_field_from_its_own_byte() {
    let mut rec = Vec::new();
    rec.push(0x40); // 0x00 cloud shell scale -> 64/256 = 0.25
    rec.extend_from_slice(&1u16.to_le_bytes()); // 0x01 ramp
    rec.extend_from_slice(&2u16.to_le_bytes()); // 0x03 cloud 0
    rec.extend_from_slice(&3u16.to_le_bytes()); // 0x05 cloud 1
    rec.extend_from_slice(&4u16.to_le_bytes()); // 0x07 sun texture
    rec.push(0x20); // 0x09 haze height -> 32/256 = 0.125
    rec.extend_from_slice(&0x9000u16.to_le_bytes()); // 0x0a scroll 0
    rec.extend_from_slice(&0x4000u16.to_le_bytes()); // 0x0c scroll 1
    rec.push(0x08); // 0x0e sun size -> 8/256
    assert_eq!(rec.len(), SKY_RECORD_LEN_V0);

    let env = EnvironmentChunk::parse(&with_skies(0x0000_0010, &rec, 1)).unwrap();
    let sky = env.skies.first().copied().unwrap();
    eq_bits(sky.cloud_shell_scale, 0.25, "cloud_shell_scale");
    eq_bits(sky.haze_height, 0.125, "haze_height");
    eq_bits(sky.sun_size, 8.0 / 256.0, "sun_size");
    assert_eq!(sky.ramp_texture.map(StringIndex::get), Some(1));
    assert_eq!(sky.cloud_texture_0.map(StringIndex::get), Some(2));
    assert_eq!(sky.cloud_texture_1.map(StringIndex::get), Some(3));
    assert_eq!(sky.sun_texture.map(StringIndex::get), Some(4));
    // 0x9000 = 36864 -> 36864/32768 - 1 = 0.125; 0x4000 -> -0.5.
    eq_bits(sky.cloud_scroll_0, 0.125, "cloud_scroll_0");
    eq_bits(sky.cloud_scroll_1, -0.5, "cloud_scroll_1");
    // The 15-byte record has no haze-bias byte at all.
    eq_bits(sky.haze_bias, 0.0, "haze_bias");
}

/// The version word's high half is the only thing that changes the sky
/// stride, and the record's extra byte is the haze bias.
#[test]
fn version_high_half_selects_the_sixteen_byte_sky_record() {
    let mut rec = vec![0u8; SKY_RECORD_LEN_V0];
    // Neutral scroll rates so the record is otherwise all-default.
    rec.splice(10..12, 0x8000u16.to_le_bytes());
    rec.splice(12..14, 0x8000u16.to_le_bytes());
    rec.push(0x80); // the v1-only trailing byte: haze bias = 0.5
    assert_eq!(rec.len(), SKY_RECORD_LEN_V1);

    let env = EnvironmentChunk::parse(&with_skies(0x0001_0010, &rec, 1)).unwrap();
    assert!(env.has_sky_haze_bias());
    let sky = env.skies.first().copied().unwrap();
    eq_bits(sky.haze_bias, 0.5, "haze_bias");
    eq_bits(sky.cloud_scroll_0, 0.0, "cloud_scroll_0");
    eq_bits(sky.cloud_scroll_1, 0.0, "cloud_scroll_1");
}

/// The same 15 leading bytes must decode identically under both strides —
/// the only difference the version makes is the trailing byte. If the two
/// readers ever drift apart, this catches it without needing a real map.
#[test]
fn both_sky_strides_agree_on_the_first_fifteen_bytes() {
    let mut v0 = vec![0u8; SKY_RECORD_LEN_V0];
    v0.splice(0..1, [0x33]);
    v0.splice(1..3, 1u16.to_le_bytes());
    v0.splice(9..10, [0x77]);
    v0.splice(10..12, 0xC000u16.to_le_bytes());
    let mut v1 = v0.clone();
    v1.push(0); // haze bias 0, matching what v0 leaves it at

    let a = EnvironmentChunk::parse(&with_skies(0x0000_0010, &v0, 1)).unwrap();
    let b = EnvironmentChunk::parse(&with_skies(0x0002_0010, &v1, 1)).unwrap();
    assert_eq!(a.skies, b.skies);
}

/// `0x8000` is the neutral scroll encoding and must decode to exactly
/// zero — not "close to". A scale or bias wrong by any amount would make
/// a still sky drift.
#[test]
fn neutral_cloud_scroll_encoding_is_exactly_zero() {
    eq_bits(super::q15_biased(0x8000), 0.0, "raw 0x8000");
    eq_bits(super::q15_biased(0), -1.0, "raw 0x0000");
    // The top of the range is one step short of +1.
    eq_bits(super::q15_biased(0xFFFF), 32767.0 / 32768.0, "raw 0xFFFF");
    // And every step is exactly 2^-15, with no accumulated error anywhere
    // in the range -- which is what makes bit comparison the right test.
    for raw in 0..=u16::MAX {
        let expected = (f32::from(raw) - 32768.0) / 32768.0;
        assert_eq!(super::q15_biased(raw).to_bits(), expected.to_bits());
    }
}

/// A zero haze height is the authored "clear sky" switch and must produce
/// `1e8`, not an infinity.
#[test]
fn zero_haze_height_yields_the_clients_sentinel_not_infinity() {
    let sky = SkyRecord {
        cloud_shell_scale: 0.0,
        haze_bias: 0.25,
        haze_height: 0.0,
        ramp_texture: None,
        cloud_texture_0: None,
        cloud_texture_1: None,
        cloud_scroll_0: 0.0,
        cloud_scroll_1: 0.0,
        sun_size: 0.0,
        sun_texture: None,
    };
    let (x, y) = sky.haze_scale();
    eq_bits(x, 1e8, "haze_scale.x at height 0");
    assert!(x.is_finite());
    eq_bits(y, -0.25, "haze_scale.y");

    let sky = SkyRecord {
        haze_height: 0.5,
        ..sky
    };
    eq_bits(sky.haze_scale().0, 4.0, "haze_scale.x at height 0.5");
}

/// The cloud record's UV scale is `1 + b * 15/256`, not `b / 256` — the
/// one field in the chunk with a bias and a non-unit step.
#[test]
fn cloud_record_uv_scale_has_the_biased_fifteen_over_256_step() {
    let mut rec = Vec::new();
    rec.push(0x80); // opacity 0.5
    rec.push(0x00); // unknown
    rec.extend_from_slice(&5000u32.to_le_bytes()); // altitude
    rec.push(0x10); // uv scale -> 1 + 16*15/256 = 1.9375
    rec.push(0x04); // scroll rate -> 4/256
    rec.extend_from_slice(&7u16.to_le_bytes()); // texture
    assert_eq!(rec.len(), CLOUD_RECORD_LEN);

    let mut cur = eden_core::Cursor::new(&rec);
    let cloud = CloudRecord::read(&mut cur).unwrap();
    eq_bits(cloud.max_opacity, 0.5, "max_opacity");
    eq_bits(cloud.altitude, 5000.0, "altitude");
    eq_bits(cloud.uv_scale, 1.9375, "uv_scale");
    eq_bits(cloud.scroll_rate, 4.0 / 256.0, "scroll_rate");
    assert_eq!(cloud.texture.map(StringIndex::get), Some(7));
    // A `1 + b/256` reading would give 1.0625, which is not 1.9375.
    assert_ne!(cloud.uv_scale.to_bits(), 1.0625f32.to_bits());
}

/// The haze record mixes unsigned and signed 32-bit fields, and the two
/// height terms are the signed ones. A uniformly-unsigned read turns a
/// negative height into ~4.29e9.
#[test]
fn haze_record_heights_are_signed_and_distances_are_not() {
    let mut rec = vec![10u8, 20, 30];
    rec.extend_from_slice(&3_000_000_000u32.to_le_bytes()); // start
    rec.extend_from_slice(&4000u32.to_le_bytes()); // end
    rec.extend_from_slice(&(-500i32).to_le_bytes()); // height 0
    rec.extend_from_slice(&(-1500i32).to_le_bytes()); // height 1
    assert_eq!(rec.len(), HAZE_RECORD_LEN);

    let mut cur = eden_core::Cursor::new(&rec);
    let haze = super::HazeRecord::read(&mut cur).unwrap();
    // The bytes are kept in their ON-DISK order: byte 0 is 10 and is BLUE.
    assert_eq!(haze.color_bgr, [10, 20, 30]);
    eq_bits(haze.start, 3_000_000_000.0, "start is unsigned");
    eq_bits(haze.end, 4000.0, "end");
    eq_bits(haze.height_0, -500.0, "height_0 is signed");
    eq_bits(haze.height_1, -1500.0, "height_1 is signed");
    // `start > end`, so this record's fog is refused and the
    // constants must be the no-haze pair rather than a reversed ramp.
    // Compared component-wise: these are exact constants, but an
    // array-wide `==` on floats is refused by this crate's lints.
    let params = haze.fog_params();
    eq_bits(params[0], 0.0, "a refused record's A");
    eq_bits(params[1], 1.0, "a refused record's B");
    // bottom = -(-500) = 500, top = -(-1500) = 1500, and 500 < 1500, so
    // the height term is ARMED -- and still off, because the selector
    // needs the depth haze on first.
    assert!(haze.height_haze_enabled());
    eq_bits(params[2], 0.0, "no height haze without depth haze");
    eq_bits(params[3], 0.0, "no height haze without depth haze");
}

/// The fog constants are the depth haze's multiply-add operands, and the
/// disabled cases are `f = 1` rather than a branch.
///
/// Fails on swapping `start` and `end`, which runs the fog backwards — thicker
/// near the camera — and looks like fog; dropping the sign on `A`, same thing;
/// and letting a refused record through as `NaN` or `inf`, which is a whole
/// undefined frame.
#[test]
fn the_fog_constants_are_the_clients_mad_operands() {
    let haze = |start: f32, end: f32| super::HazeRecord {
        color_bgr: [0, 0, 0],
        start,
        end,
        height_0: 0.0,
        height_1: 0.0,
    };

    // start 1000, end 5000: span 4000, so A = -1/4000 and B = 5/4.
    let [a, b, height_z, height_w] = haze(1000.0, 5000.0).fog_params();
    // Equal heights: the height term is not armed, so this is mode 0.
    eq_bits(height_z, 0.0, "mode 0");
    eq_bits(height_w, 0.0, "mode 0");
    assert!((a - -0.000_25).abs() < 1e-9, "A = {a}");
    assert!((b - 1.25).abs() < 1e-6, "B = {b}");

    // The two ends, evaluated the way the shader will: `f = z * A + b`.
    // At `start` the fog must be fully clear and at `end` fully fogged --
    // and in THAT order, which is what a swap breaks.
    let f = |z: f32| z.mul_add(a, b);
    assert!(
        (f(1000.0) - 1.0).abs() < 1e-5,
        "clear at the start distance"
    );
    assert!(f(5000.0).abs() < 1e-5, "fully fogged at the end distance");
    assert!(f(3000.0) > 0.4 && f(3000.0) < 0.6, "monotone in between");

    // Every refusal is the no-haze constant, not a NaN and
    // not an infinity. `start == end` is refused too -- see `fog_params`'
    // docs.
    for (start, end, why) in [
        (0.0, 0.0, "end is zero"),
        (100.0, 0.0, "end is zero with a live start"),
        (5000.0, 1000.0, "start beyond end"),
        (2000.0, 2000.0, "zero span: the client divides by zero here"),
    ] {
        let params = haze(start, end).fog_params();
        eq_bits(params[0], 0.0, why);
        eq_bits(params[1], 1.0, why);
        assert!(params.iter().all(|v| v.is_finite()));
        // f = 1 everywhere: the mix is a no-op at any depth.
        assert!((0.0_f32.mul_add(params[0], params[1]) - 1.0).abs() < f32::EPSILON);
        assert!((9e9_f32.mul_add(params[0], params[1]) - 1.0).abs() < f32::EPSILON);
    }
}

/// The multiplier scales `end`, the multiplier floored at 0.1.
///
/// Fails on scaling `start` or the heights too, or dropping the floor.
#[test]
fn the_haze_multiplier_scales_the_end_alone_and_is_floored() {
    let haze = super::HazeRecord {
        color_bgr: [1, 2, 3],
        start: 2300.0,
        end: 6970.0,
        height_0: 250.0,
        height_1: -1811.0,
    };
    let scaled = haze.with_haze_multiplier(2.0);
    eq_bits(scaled.end, 13_940.0, "end doubled");
    assert_eq!(
        super::HazeRecord {
            end: haze.end,
            ..scaled
        },
        haze,
        "only the end moves"
    );
    let floored = haze.with_haze_multiplier(0.0);
    eq_bits(floored.end, 6970.0 * super::HAZE_MULTIPLIER_FLOOR, "floor");
    let nan = haze.with_haze_multiplier(f32::NAN);
    eq_bits(nan.end, 6970.0 * super::HAZE_MULTIPLIER_FLOOR, "NaN floors");
}

/// The height operands, evaluated the way the shaders evaluate them, on
/// map 248's record: `height_0 = 0`, `height_1 = -530`, the water plane at z 0.
///
/// Fails on dropping either negation (the band lands above the sea instead of
/// below it, so `z = 0` fogs and `z = 530` clears); swapping `top` for `bottom`
/// in `w` (same inversion); `1/(2d)` uploaded as `z` (the near ramp reaches
/// twice as far).
#[test]
fn the_height_operands_put_map_248s_murk_below_the_sea() {
    let haze = super::HazeRecord {
        color_bgr: [0, 0, 0],
        start: 1000.0,
        end: 5000.0,
        height_0: 0.0,
        height_1: -530.0,
    };
    let [_, _, z, w] = haze.fog_params();
    // d = top - bottom = 530 - 0.
    assert!((z - 1.0 / 530.0).abs() < 1e-9, "z = 1/d, got {z}");
    assert!((w - 1.0).abs() < 1e-6, "w = top/d = 530/530, got {w}");

    // Game world z; elevation is -z, so +530 is 530 BELOW the sea.
    let height = |world_z: f32| w - world_z * z;
    assert!((height(0.0) - 1.0).abs() < 1e-6, "clear at the sea surface");
    assert!(height(530.0).abs() < 1e-6, "fully hazed 530 below it");
    assert!(height(-100.0) > 1.0, "above the sea the term cannot bind");

    // The near ramp: `1 - Zv/(2d)` reaches 0 at Zv = 2d = 1060.
    let near = |zv: f32| 1.0 - zv * 0.5 * z;
    assert!((near(1060.0)).abs() < 1e-6, "the ramp ends at 2d");
}

/// The height-haze predicate is inverted by two negations,
/// which is exactly the shape that gets copied wrong.
///
/// Fails on writing `height_0 < height_1`, the reading a glance at
/// `bottom < top` gives before the negations are substituted.
#[test]
fn the_height_haze_predicate_survives_the_clients_two_negations() {
    let at = |h0: f32, h1: f32| {
        super::HazeRecord {
            color_bgr: [0, 0, 0],
            start: 0.0,
            end: 0.0,
            height_0: h0,
            height_1: h1,
        }
        .height_haze_enabled()
    };
    // bottom = -h0 = -100, top = -h1 = -900 -> bottom < top is FALSE.
    assert!(!at(100.0, 900.0));
    // bottom = -900, top = -100 -> -900 < -100 is TRUE.
    assert!(at(900.0, 100.0));
    // Equal heights are a zero-thickness band: disabled.
    assert!(!at(500.0, 500.0));
}

/// The wind elevation wrap: bytes above a quarter turn come back
/// negative, which is what makes the sign of derived flow vectors depend
/// on the map.
#[test]
fn wind_elevation_wraps_above_a_quarter_turn() {
    let read = |raw: u8| {
        let bytes = [0u8, raw, 0, 0];
        let mut cur = eden_core::Cursor::new(&bytes);
        super::WindRecord::read(&mut cur).unwrap().elevation
    };
    // 64/256 of a turn is exactly pi/2 and must NOT wrap (the test is a
    // strict `>`), while 65 must.
    eq_bits(read(64), std::f32::consts::FRAC_PI_2, "elevation byte 64");
    assert!(read(65) < 0.0);
    assert!(read(200) < 0.0);
    eq_bits(read(0), 0.0, "elevation byte 0");
    // The wrapped band is exactly bytes 65..=255: 191 of the 256 codes.
    let wrapped = (0..=255u8).filter(|&b| read(b) < 0.0).count();
    assert_eq!(wrapped, 191);
}

#[test]
fn wind_force_uses_the_thousand_over_256_scale() {
    let bytes = [0u8, 0, 0, 255];
    let mut cur = eden_core::Cursor::new(&bytes);
    let wind = super::WindRecord::read(&mut cur).unwrap();
    eq_bits(wind.force, 255.0 * (1000.0 / 256.0), "force");
    // 3.90625 per step, not 1/256: a `q8` reading would give 255/256.
    assert!(wind.force > 996.0);
}

/// The sun direction is a *constructed* field — no record stores it — so
/// the invariants worth pinning are: `y` is exactly zero, the vector is
/// unit length, and the four cardinal angle bytes land exactly on the axes.
#[test]
fn sun_direction_is_constructed_from_the_single_angle_byte() {
    let at = |raw: u8| {
        super::GlobalRecord {
            selectors: super::Selectors::default(),
            sun_angle_raw: raw,
        }
        .sun_direction()
    };

    // Byte 0 is +X exactly; byte 64 is a quarter turn, byte 128 is -X.
    let [x, y, z] = at(0);
    eq_bits(x, 1.0, "byte 0 -> x");
    eq_bits(y, 0.0, "byte 0 -> y");
    eq_bits(z, 0.0, "byte 0 -> z");
    eq_bits(at(128)[0], -1.0, "byte 128 -> x");

    for raw in 0..=255u8 {
        let [x, y, z] = at(raw);
        eq_bits(y, 0.0, "y is a literal zero in the client, for every angle");
        let len_sq = x * x + z * z;
        assert!(
            (len_sq - 1.0).abs() < 1e-6,
            "byte {raw}: direction must be unit, got {len_sq}"
        );
    }
}

#[test]
fn selector_flags_match_the_clients_bit_assignment() {
    let mut sel = super::Selectors::default();
    assert_eq!(sel.flags(), 0);
    sel.sky = 1;
    assert_eq!(sel.flags(), 0x40, "sky is bit 0x40");
    sel.cloud = 1;
    assert_eq!(sel.flags(), 0x41, "cloud sheet is bit 0x01");
    sel.sound = 3;
    assert_eq!(sel.flags(), 0x61, "sound is bit 0x20, NOT 0x10");
    sel.wind = 2;
    assert_eq!(sel.flags(), 0x161);
    // Bit 0x10 is unreachable: no selector maps to it.
    let all = super::Selectors {
        cloud: 1,
        effect: 1,
        haze: 1,
        light: 1,
        sound: 1,
        sky: 1,
        water: 1,
        wind: 1,
    };
    assert_eq!(all.flags(), 0x1EF);
    assert_eq!(all.flags() & 0x10, 0, "there is no bit 0x10");
}

#[test]
fn a_zone_selecting_index_zero_has_no_sky_and_no_cloud() {
    let mut zone = vec![0u8; ZONE_RECORD_LEN];
    zone.splice(16..20, (-1000i32).to_le_bytes());
    zone.splice(24..28, 400u32.to_le_bytes());
    let buf = payload(0x0000_0010, &[0u8; SKY_RECORD_LEN_V0], 1, &zone, 1);

    let env = EnvironmentChunk::parse(&buf).unwrap();
    let zone = env.zones.first().copied().unwrap();
    eq_bits(zone.centre_x, -1000.0, "centre_x is signed");
    assert_eq!(zone.inner_radius, 400);
    eq_bits(zone.inner_radius_sq(), 160_000.0, "inner_radius_sq");
    assert!(env.zone_sky(&zone).is_none(), "selector 0 means no sky");
    assert!(env.zone_cloud(&zone).is_none());
    assert_eq!(zone.selectors.flags(), 0);
}

#[test]
fn a_selector_past_the_end_of_its_array_is_rejected() {
    let mut buf = minimal();
    // Rewrite the defaults record’s sky selector -- the 6th of the eight
    // u16s at the start of that record -- to 5, while only one sky exists.
    let zone_subchunk = SUBCHUNK_HEADER_LEN + 2;
    let pos = buf.len() - zone_subchunk - GLOBAL_RECORD_LEN + 10;
    buf.splice(pos..pos + 2, 5u16.to_le_bytes());
    assert_eq!(
        EnvironmentChunk::parse(&buf).unwrap_err(),
        EnvError::SelectorOutOfRange {
            tag: 5,
            index: 5,
            count: 1
        }
    );
}

/// An empty array is rejected, because the defaults record’s index-0
/// lookup into it has nothing to find. This is why record 0 exists.
#[test]
fn an_empty_record_array_is_rejected_because_index_zero_must_resolve() {
    let no_clouds = [(0, 0, &[][..])];
    let buf = env_payload(0x0000_0010, &no_clouds, [0; 8], &[], 0);
    assert_eq!(
        EnvironmentChunk::parse(&buf).unwrap_err(),
        EnvError::SelectorOutOfRange {
            tag: 0,
            index: 0,
            count: 0
        }
    );
}

#[test]
fn bad_magic_is_rejected_before_anything_else() {
    let mut buf = minimal();
    buf.splice(0..4, 0xDEAD_BEEFu32.to_le_bytes());
    assert_eq!(
        EnvironmentChunk::parse(&buf).unwrap_err(),
        EnvError::BadMagic { found: 0xDEAD_BEEF }
    );
}

#[test]
fn a_wrong_version_low_half_is_rejected_and_a_right_one_with_junk_high_is_not() {
    let mut buf = minimal();
    buf.splice(4..8, 0x0000_0011u32.to_le_bytes());
    assert_eq!(
        EnvironmentChunk::parse(&buf).unwrap_err(),
        EnvError::UnsupportedVersion { found: 0x11 }
    );

    // A non-zero high half is legal -- it selects the 16-byte sky record,
    // so the payload has to be built for that stride. Flipping it on a
    // payload built for 15-byte records desynchronises the walk instead,
    // which is the next assertion and is the point of the field.
    let buf = with_skies(0x00AB_0010, &[0u8; SKY_RECORD_LEN_V1], 1);
    let env = EnvironmentChunk::parse(&buf).unwrap();
    assert!(env.has_sky_haze_bias());
    assert_eq!(env.skies.len(), 1);

    let mut buf = minimal();
    buf.splice(4..8, 0x00AB_0010u32.to_le_bytes());
    assert!(
        matches!(
            EnvironmentChunk::parse(&buf),
            Err(EnvError::UnexpectedTag { expected: 6, .. })
        ),
        "the stride is load-bearing: a 15-byte record read as 16 bytes \
         leaves the walk one byte into the next sub-chunk"
    );
}

#[test]
fn sub_chunks_out_of_order_are_rejected() {
    let mut buf = ENV_MAGIC.to_le_bytes().to_vec();
    buf.extend_from_slice(&0x0000_0010u32.to_le_bytes());
    buf.extend(counted(1, 0, &[])); // tag 1 where tag 0 belongs
    assert_eq!(
        EnvironmentChunk::parse(&buf).unwrap_err(),
        EnvError::UnexpectedTag {
            expected: 0,
            found: 1
        }
    );
}

/// **The sub-chunk header is one byte.** A tag byte followed immediately
/// by its `u16` count must be consumed as exactly three bytes, so the
/// fourth byte is read as the *next* sub-chunk's tag.
///
/// A phantom `u32` size between the tag and the count eats four bytes the
/// file does not contain. Under that framing this payload runs out of bytes
/// inside the size word and fails as truncation instead, so a size field cannot
/// pass this test quietly.
#[test]
fn the_sub_chunk_header_is_a_bare_tag_byte_with_no_size_field() {
    let mut buf = ENV_MAGIC.to_le_bytes().to_vec();
    buf.extend_from_slice(&0x0000_0010u32.to_le_bytes());
    buf.push(0); // tag 0
    buf.extend_from_slice(&0u16.to_le_bytes()); // count 0, immediately
    buf.push(0x7F); // must be read as tag 1's position
    assert_eq!(buf.len(), 12, "8 header + 1 tag + 2 count + 1 sentinel");

    assert_eq!(
        EnvironmentChunk::parse(&buf).unwrap_err(),
        EnvError::UnexpectedTag {
            expected: 1,
            found: 0x7F
        },
        "the walk must be exactly 3 bytes past tag 0, not 7"
    );
}

/// A hostile `count` is the **only** allocation lever in this format —
/// there is no size, no offset and no field that multiplies another — and
/// `bounded_count` is the only thing in front of it.
///
/// Pinned at two places: the first array, and **wind**, which decodes 4
/// on-disk bytes into 16 in memory and is therefore the array a hostile
/// count buys the most from.
#[test]
fn an_implausible_record_count_fails_before_allocating() {
    let cursor_kind = |buf: &[u8]| match EnvironmentChunk::parse(buf) {
        Err(EnvError::Cursor(e)) => e.kind,
        other => panic!("expected a bounded cursor error, got {other:?}"),
    };

    // 65535 cloud records of 10 bytes each, claimed with zero bytes left.
    let mut buf = ENV_MAGIC.to_le_bytes().to_vec();
    buf.extend_from_slice(&0x0000_0010u32.to_le_bytes());
    buf.push(0);
    buf.extend_from_slice(&u16::MAX.to_le_bytes());
    assert_eq!(
        cursor_kind(&buf),
        CursorErrorKind::ImplausibleCount {
            count: 65535,
            stride: 10,
            available: 0
        },
        "the count must be rejected as a named, bounded error -- not \
         merely as some truncation later on"
    );

    // The same lever at the widest expansion in the chunk.
    let mut buf = ENV_MAGIC.to_le_bytes().to_vec();
    buf.extend_from_slice(&0x0000_0010u32.to_le_bytes());
    buf.extend(counted(0, 1, &[0u8; CLOUD_RECORD_LEN]));
    buf.extend(counted(1, 1, &[0u8; EFFECT_RECORD_LEN]));
    buf.extend(counted(2, 1, &[0u8; HAZE_RECORD_LEN]));
    buf.extend(counted(3, 1, &[0u8; LIGHT_RECORD_LEN]));
    buf.extend(counted(4, 1, &[0u8; SOUND_RECORD_LEN]));
    buf.extend(counted(5, 1, &[0u8; SKY_RECORD_LEN_V0]));
    buf.extend(counted(6, 1, &[0u8; WATER_RECORD_LEN]));
    buf.push(7);
    buf.extend_from_slice(&u16::MAX.to_le_bytes());
    assert!(matches!(
        cursor_kind(&buf),
        CursorErrorKind::ImplausibleCount {
            count: 65535,
            stride: 4,
            ..
        }
    ));
}

/// The 8-byte light record, byte by byte.
///
/// Every byte is a different value, so a transposed field cannot pass —
/// and in particular the two `(colour, intensity)` pairs cannot be
/// swapped, which is the mistake the record's symmetry invites.
#[test]
fn light_record_decodes_each_byte_from_its_own_offset() {
    // Bytes 0..3 ambient B,G,R; byte 3 ambient intensity;
    // bytes 4..7 colour B,G,R; byte 7 intensity.
    let rec = [0x10u8, 0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x80];
    let env = EnvironmentChunk::parse(&with_lights(&rec, 1, 0)).unwrap();
    let light = *env.lights.first().unwrap();

    assert_eq!(light.ambient_bgr, [0x10, 0x20, 0x30]);
    assert_eq!(light.color_bgr, [0x50, 0x60, 0x70]);
    let (amb_i, col_i) = (f32::from(0x40u8) / 256.0, f32::from(0x80u8) / 256.0);
    eq_bits(light.ambient_intensity, amb_i, "ambient_intensity");
    eq_bits(light.intensity, col_i, "intensity");

    // The accessors reverse to R,G,B and divide by 255, not 256. Both
    // conversions are checked together because either alone would look
    // plausible in isolation.
    let [r, g, b] = light.ambient_rgb();
    eq_bits(r, amb_i * f32::from(0x30u8) / 255.0, "ambient r");
    eq_bits(g, amb_i * f32::from(0x20u8) / 255.0, "ambient g");
    eq_bits(b, amb_i * f32::from(0x10u8) / 255.0, "ambient b");
    let [r, g, b] = light.color_rgb();
    eq_bits(r, col_i * f32::from(0x70u8) / 255.0, "colour r");
    eq_bits(g, col_i * f32::from(0x60u8) / 255.0, "colour g");
    eq_bits(b, col_i * f32::from(0x50u8) / 255.0, "colour b");
}

/// A light's two selectors — the zone's and the map's — behave
/// differently on index `0`.
#[test]
fn zone_light_reports_the_presence_flag_and_global_light_does_not() {
    let two = [
        0, 0, 0, 0, 0, 0, 0, 0, // record 0: the neutral slot
        1, 2, 3, 4, 5, 6, 7, 8, // record 1
    ];

    // A zone selecting 0 has its `0x08` flag bit clear, so `zone_light`
    // reports absence even though `lights[0]` was parsed.
    let env = EnvironmentChunk::parse(&with_lights(&two, 2, 0)).unwrap();
    let zone = env.zones.first().unwrap();
    assert_eq!(zone.selectors.flags() & 0x08, 0);
    assert!(env.zone_light(zone).is_none());
    assert_eq!(env.lights.len(), 2, "record 0 is still parsed");
    // The defaults record's flag word is all-ones, so selector 0 there is a
    // real light, not absence.
    assert_eq!(env.global_light(), env.lights.first());

    // A zone selecting 1 gets record 1, indexed 0-based with no `- 1`.
    let env = EnvironmentChunk::parse(&with_lights(&two, 2, 1)).unwrap();
    let zone = env.zones.first().unwrap();
    assert_eq!(zone.selectors.flags() & 0x08, 0x08);
    let light = env.zone_light(zone).copied().unwrap();
    assert_eq!(light.ambient_bgr, [1, 2, 3]);
    assert_eq!(light.color_bgr, [5, 6, 7]);

    // The sun angle is not in the light array, so the assembled
    // `light` takes it from the tag-8 record for every zone alike.
    let (same, angle) = env.zone_light_full(zone).unwrap();
    assert_eq!(*same, light);
    eq_bits(angle, env.defaults.sun_angle(), "sun angle");
}

/// The light selector is range-checked against the **decoded** array now
/// that tag 3 is parsed rather than skipped. The count it is checked
/// against must not have moved.
#[test]
fn a_light_selector_past_the_array_is_rejected() {
    let one = [0u8; LIGHT_RECORD_LEN];
    let err = EnvironmentChunk::parse(&with_lights(&one, 1, 1)).unwrap_err();
    assert_eq!(
        err,
        EnvError::SelectorOutOfRange {
            tag: 3,
            index: 1,
            count: 1
        }
    );
}

/// The decoded records are **wider than their on-disk form**, so this
/// parser's heap bound is a multiple of the input length rather than the
/// input length. The module docs' point 2 quotes 4x; this is where that number
/// comes from, and adding a field to any record moves it here first.
#[test]
fn decoded_records_are_wider_than_their_on_disk_form() {
    let widths = [
        ("cloud", CLOUD_RECORD_LEN, size_of::<CloudRecord>()),
        (
            "effect",
            EFFECT_RECORD_LEN,
            size_of::<super::EffectRecord>(),
        ),
        ("haze", HAZE_RECORD_LEN, size_of::<super::HazeRecord>()),
        ("light", LIGHT_RECORD_LEN, size_of::<super::LightRecord>()),
        ("sky (15-byte)", SKY_RECORD_LEN_V0, size_of::<SkyRecord>()),
        ("sky (16-byte)", SKY_RECORD_LEN_V1, size_of::<SkyRecord>()),
        ("wind", WIND_RECORD_LEN, size_of::<super::WindRecord>()),
        ("zone", ZONE_RECORD_LEN, size_of::<super::ZoneRecord>()),
    ];
    for (what, disk, mem) in widths {
        assert!(
            mem <= disk.saturating_mul(4),
            "{what}: {mem} bytes in memory from {disk} on disk exceeds \
             the 4x bound the module docs quote for maximum allocation"
        );
    }
    // Wind is the worst case and sits exactly on the bound: 4 bytes of
    // input become a 16-byte record, so `4 * input.len()` is tight.
    assert_eq!(size_of::<super::WindRecord>(), WIND_RECORD_LEN * 4);
}

/// A payload whose **effect** array holds `records` (`count` of them) and
/// whose defaults select effect `selected`.
fn with_effects(records: &[u8], count: u16, selected: u16) -> Vec<u8> {
    let effects = [(1, count, records)];
    let selectors = [0, selected, 0, 0, 0, 0, 0, 0];
    env_payload(0x0000_0010, &effects, selectors, &[], 0)
}

/// **THE POST BLOCK IS THE SELECTED RECORD'S SIX BYTES.** Two records, the
/// defaults selecting the second, whose bytes are a retail-shaped block:
/// bloom 109 (0.4258), tint B 255, tint A 0, colour B/G/R 61, 206, 255.
///
/// Fails on reading record 0 (the selector ignored), a presence-flag gate on
/// index 0, `/255` instead of `/256`, the two tint bytes swapped,
/// or the colour reordered to R, G, B.
#[test]
fn the_post_block_is_the_selected_effect_record() {
    let mut records = vec![7u8, 7, 7, 7, 7, 7];
    records.extend_from_slice(&[109, 255, 0, 61, 206, 255]);
    let env = EnvironmentChunk::parse(&with_effects(&records, 2, 1)).expect("parses");
    assert_eq!(env.effects.len(), 2);
    let post = env.effect(&env.defaults.selectors).expect("in range");
    assert_eq!(post.bloom.to_bits(), (109.0_f32 / 256.0).to_bits());
    assert_eq!(post.tint_b.to_bits(), (255.0_f32 / 256.0).to_bits());
    assert_eq!(post.tint_a.to_bits(), 0.0_f32.to_bits());
    assert_eq!(post.tint_colour_bgr, [61, 206, 255]);
    // Index 0 is imported too: no presence gate.
    let first = EnvironmentChunk::parse(&with_effects(&records, 2, 0)).expect("parses");
    let zero = first.effect(&first.defaults.selectors).expect("in range");
    assert_eq!(zero.bloom.to_bits(), (7.0_f32 / 256.0).to_bits());
}

/// Malformed effect arrays: a selector past the array, a count the
/// payload cannot hold, and a record cut short.
#[test]
fn a_malformed_effect_array_is_refused() {
    let records = [0u8; EFFECT_RECORD_LEN];
    assert_eq!(
        EnvironmentChunk::parse(&with_effects(&records, 1, 1)).unwrap_err(),
        EnvError::SelectorOutOfRange {
            tag: 1,
            index: 1,
            count: 1
        }
    );
    // Claims 60,000 records; the payload holds one.
    assert!(matches!(
        EnvironmentChunk::parse(&with_effects(&records, 60_000, 0)).unwrap_err(),
        EnvError::Cursor(_)
    ));
    // One record's worth of count, five bytes of record: the walk lands
    // on a data byte where tag 2 should be.
    assert!(EnvironmentChunk::parse(&with_effects(&records[..5], 1, 0)).is_err());
}

#[test]
fn truncation_at_every_length_fails_cleanly() {
    let full = minimal();
    for n in 0..full.len() {
        let err = EnvironmentChunk::parse(full.get(..n).unwrap()).unwrap_err();
        assert!(
            !matches!(err, EnvError::SelectorOutOfRange { .. }),
            "a truncated payload must fail as truncation, not as bad data (len {n})"
        );
    }
}

mod properties {
    use super::{ENV_MAGIC, EnvironmentChunk, minimal};

    quickcheck::quickcheck! {
        /// No byte sequence makes `parse` panic.
        fn qc_parse_never_panics(bytes: Vec<u8>) -> bool {
            let _ = EnvironmentChunk::parse(&bytes);
            true
        }

        /// A valid 8-byte header followed by arbitrary bytes reaches much
        /// deeper into the sub-chunk walk than random input does, and
        /// still never panics.
        fn qc_parse_never_panics_with_valid_header(tail: Vec<u8>) -> bool {
            let mut buf = ENV_MAGIC.to_le_bytes().to_vec();
            buf.extend_from_slice(&0x0000_0010u32.to_le_bytes());
            buf.extend(tail);
            let _ = EnvironmentChunk::parse(&buf);
            true
        }

        /// Corrupting any single byte of a valid minimal payload must
        /// either parse or fail cleanly -- never panic, and never produce
        /// more records than the payload could hold.
        fn qc_single_byte_corruption_is_safe(at: usize, value: u8) -> bool {
            let mut buf = minimal();
            // Bitmask rather than a modulo: the divisor would be a
            // non-literal, which the workspace's arithmetic lint rejects.
            // 0xFF covers the whole 174-byte payload; the indices past its
            // end simply leave the payload untouched.
            let at = at & 0xFF;
            if let Some(slot) = buf.get_mut(at) {
                *slot = value;
            }
            let len = buf.len();
            match EnvironmentChunk::parse(&buf) {
                Ok(env) => {
                    env.skies.len() <= len
                        && env.clouds.len() <= len
                        && env.zones.len() <= len
                }
                Err(_) => true,
            }
        }
    }
}

/// **the environment fade `(a, b)` copies tag `b`'s volume into tag
/// `a`'s volume, or into the defaults when `a` names no volume (a `b`
/// selector of 0 keeps the defaults' own); an unknown `b` changes
/// nothing.** Fails on copying into the wrong record, or overwriting the
/// defaults with a volume's "inherit" zeroes.
#[test]
fn env_fade_copies_the_named_volume_into_the_defaults_or_a_volume() {
    let rec = [0_u8; SKY_RECORD_LEN_V0];
    let mut env = EnvironmentChunk::parse(&with_skies(0x0000_0010, &rec, 1)).unwrap();
    let zone = |sky: u16, haze: u16| ZoneRecord {
        selectors: Selectors {
            haze,
            sky,
            ..Selectors::default()
        },
        centre_x: 0.0,
        centre_y: 0.0,
        inner_radius: 10,
        outer_radius: 20,
    };
    env.zones = vec![zone(1, 0), zone(0, 2)];
    env.zone_tags = vec![
        EnvTag {
            tag: 7,
            index: 0,
            flags: 0,
        },
        EnvTag {
            tag: 9,
            index: 1,
            flags: 1,
        },
        EnvTag {
            tag: 3,
            index: 0xFFFF,
            flags: 0,
        },
    ];
    env.defaults.selectors.sky = 5;
    env.defaults.selectors.haze = 6;
    // The defaults (tag 3, and an unknown tag alike) take volume 0's sky,
    // keeping their own haze (volume 0's is 0, "inherit").
    assert!(env.env_fade(3, 7));
    assert_eq!(
        (env.defaults.selectors.sky, env.defaults.selectors.haze),
        (1, 6)
    );
    // Volume 0 takes volume 1's selectors whole.
    assert!(env.env_fade(7, 9));
    assert_eq!(env.zones[0].selectors, zone(0, 2).selectors);
    assert_eq!(env.zones[0].outer_radius, 20, "the shape is kept");
    // `b` must name a volume.
    assert!(!env.env_fade(7, 42));
    assert!(!env.env_fade(7, 3), "the defaults are not a source");
}
