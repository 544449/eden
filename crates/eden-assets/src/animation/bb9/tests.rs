use super::{
    ANGLE_BIAS, ANGLE_SCALE, BB9_FLAG_ACTION_POINTS, BB9_FLAG_BONES, BB9_FLAG_PHASE_TIMING,
    BB9_HEADER_LEN, Bb9Chunk, quaternion_from_angle_words,
};
use crate::animation::AnimationError;

/// Exact bitwise comparison. These are byte round-trips: the decoded
/// value must be the literal that was written, not merely close to it, so
/// comparing bit patterns is both stricter and free of a float equality.
fn bits<const N: usize>(values: [f32; N]) -> [u32; N] {
    values.map(f32::to_bits)
}

/// Encodes one VLE key-time delta, for building fixture streams.
fn time_byte(magnitude: u8, add: bool) -> u8 {
    assert!(magnitude <= 0x3F);
    magnitude | if add { 0x40 } else { 0 }
}

/// A 44-byte header with the given flags and counts.
fn header(flags: u32, cylinders: u32, segments: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(BB9_HEADER_LEN);
    for word in [
        0x26,
        0xdead_beef,
        flags,
        0x1111_1111,
        0x2222_2222,
        cylinders,
        segments,
        0,
        0,
        0,
        0,
    ] {
        out.extend_from_slice(&u32::to_le_bytes(word));
    }
    assert_eq!(out.len(), BB9_HEADER_LEN);
    out
}

fn f32s(values: [f32; 3]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

#[test]
fn a_bare_header_is_the_minimum_valid_input() {
    let bytes = header(0, 0, 0);
    let chunk = Bb9Chunk::parse(&bytes).expect("a header alone is a valid chunk");
    assert_eq!(chunk.version(), 0x26);
    assert_eq!(chunk.header().word_04, 0xdead_beef);
    assert_eq!(chunk.bounding_cylinders(), []);
    assert_eq!(chunk.action_points(), []);
    assert_eq!(chunk.bones(), []);
    assert!(chunk.phase().is_none());
    assert_eq!(chunk.segments(), []);
    assert_eq!(chunk.consumed_bytes(), BB9_HEADER_LEN);
}

#[test]
fn every_truncation_of_the_header_is_refused() {
    let full = header(0, 0, 0);
    for len in 0..BB9_HEADER_LEN {
        let short = full.get(..len).expect("a prefix");
        assert!(
            Bb9Chunk::parse(short).is_err(),
            "{len} bytes must not decode a 44-byte header"
        );
    }
}

#[test]
fn a_hostile_count_reserves_nothing() {
    // A header, then a section that starts with `words`.
    let section = |flags: u32, words: &[u32]| {
        let mut bytes = header(flags, 0, 0);
        bytes.extend(words.iter().flat_map(|w| w.to_le_bytes()));
        bytes
    };
    // One bone declaring 65,535 rotation keys with nothing after it.
    let mut keys = section(BB9_FLAG_BONES, &[1, 0]);
    keys.extend(f32s([0.0; 3]));
    keys.extend_from_slice(&0u32.to_le_bytes());
    keys.extend_from_slice(&0u16.to_le_bytes());
    keys.extend_from_slice(&u16::MAX.to_le_bytes());
    keys.extend_from_slice(&0u16.to_le_bytes());
    for (name, bytes) in [
        ("cylinder count", header(0, u32::MAX, 0)),
        ("segment count", header(0, 0, u32::MAX)),
        (
            "sequence count",
            section(BB9_FLAG_ACTION_POINTS, &[u32::MAX]),
        ),
        ("bone count", section(BB9_FLAG_BONES, &[u32::MAX, 0])),
        ("key count", keys),
    ] {
        assert!(
            matches!(Bb9Chunk::parse(&bytes), Err(AnimationError::Cursor(_))),
            "{name}"
        );
    }
}

#[test]
fn the_bone_section_consumes_eight_bytes_before_the_first_bone() {
    // The second word. If a reader took four bytes here, the first bone's pivot
    // would start on the word below and every field after it would be four
    // bytes out -- which is why the fixture puts a recognisable value there.
    let mut bytes = header(BB9_FLAG_BONES, 0, 0);
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(&3u32.to_le_bytes());
    bytes.extend(f32s([1.5, 2.5, 3.5]));
    bytes.extend_from_slice(&0x0000_0002u32.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());

    let chunk = Bb9Chunk::parse(&bytes).expect("one keyless bone");
    assert_eq!(chunk.bone_section_word(), Some(3));
    let bone = chunk.bones().first().expect("one bone");
    assert_eq!(bits(bone.record.pivot), bits([1.5, 2.5, 3.5]));
    assert_eq!(bone.record.hierarchy_byte(), 2);
    assert!(bone.keys.is_static());
    assert_eq!(chunk.consumed_bytes(), bytes.len());
}

#[test]
fn a_translation_track_decodes_times_then_values() {
    let mut bytes = header(BB9_FLAG_BONES, 0, 0);
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend(f32s([0.0; 3]));
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    // times: 0, then +10
    bytes.push(time_byte(0, true));
    bytes.push(time_byte(10, true));
    bytes.extend(f32s([1.0, 2.0, 3.0]));
    bytes.extend(f32s([4.0, 5.0, 6.0]));

    let chunk = Bb9Chunk::parse(&bytes).expect("one animated bone");
    let keys = &chunk.bones().first().expect("one bone").keys;
    assert_eq!(keys.translation.len(), 2);
    let first = keys.translation.first().expect("the first key");
    let second = keys.translation.get(1).expect("the second key");
    assert_eq!(first.tick, 0);
    assert_eq!(bits(first.value), bits([1.0, 2.0, 3.0]));
    assert_eq!(second.tick, 10);
    assert_eq!(bits(second.value), bits([4.0, 5.0, 6.0]));
    assert_eq!(chunk.consumed_bytes(), bytes.len());
}

#[test]
fn the_sections_are_read_in_the_clients_order() {
    let mut bytes = header(
        BB9_FLAG_ACTION_POINTS | BB9_FLAG_BONES | BB9_FLAG_PHASE_TIMING,
        1,
        1,
    );
    // 2: one bounding cylinder, uninterpreted.
    bytes.extend_from_slice(&[0xAA; 16]);
    // 3: one sequence.
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(&0x1234_5678u32.to_le_bytes());
    bytes.extend(f32s([1.0, 2.0, 3.0]));
    bytes.extend_from_slice(&7u32.to_le_bytes());
    bytes.extend_from_slice(&9u32.to_le_bytes());
    // 4: one keyless bone.
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend(f32s([0.0; 3]));
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    // 5: two phase entries -- two u32 then two u8.
    bytes.extend_from_slice(&2u32.to_le_bytes());
    bytes.extend_from_slice(&100u32.to_le_bytes());
    bytes.extend_from_slice(&200u32.to_le_bytes());
    bytes.extend_from_slice(&[5, 6]);
    // 6: one segment.
    bytes.extend_from_slice(&0xCAFE_0001u32.to_le_bytes());
    bytes.extend_from_slice(&10u32.to_le_bytes());
    bytes.extend_from_slice(&20u32.to_le_bytes());
    bytes.push(1);
    bytes.push(2);
    bytes.extend_from_slice(&0.25f32.to_le_bytes());
    bytes.extend_from_slice(&999u32.to_le_bytes());

    let chunk = Bb9Chunk::parse(&bytes).expect("a chunk with every section");
    assert_eq!(chunk.bounding_cylinders(), &[0xAA; 16]);
    let point = chunk.action_points().first().expect("one action point");
    assert_eq!(point.id, 0x1234_5678);
    assert_eq!(bits(point.position), bits([1.0, 2.0, 3.0]));
    let tail = [7u32.to_le_bytes(), 9u32.to_le_bytes()].concat();
    assert_eq!(point.unknown.as_slice(), tail.as_slice());
    assert_eq!(chunk.bones().len(), 1);

    let phase = chunk.phase().expect("a phase block");
    assert_eq!(phase.count(), 2);
    assert_eq!(phase.times().collect::<Vec<_>>(), vec![100, 200]);
    assert_eq!(phase.phase_flags(), &[5, 6]);

    let segment = chunk.segments().first().expect("one segment");
    assert_eq!(segment.hash, 0xCAFE_0001);
    assert_eq!(segment.start_tick, 10);
    assert_eq!(segment.end_tick, 20);
    assert_eq!(segment.phase_start, 1);
    assert_eq!(segment.phase_end, 2);
    // The two fields in file order.
    assert_eq!(segment.param.to_bits(), 0.25f32.to_bits());
    assert_eq!(segment.loop_start_offset, 999);

    assert_eq!(chunk.consumed_bytes(), bytes.len());
}

#[test]
fn a_clear_flag_skips_its_section_entirely() {
    // Same bytes as a sequence section, but the flag is clear, so they
    // must be read as the segment array instead. This is the test that
    // fails if a flag is dropped.
    let mut bytes = header(0, 0, 1);
    bytes.extend_from_slice(&0xCAFE_0002u32.to_le_bytes());
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(&2u32.to_le_bytes());
    bytes.push(0);
    bytes.push(0);
    bytes.extend_from_slice(&0.0f32.to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());

    let chunk = Bb9Chunk::parse(&bytes).expect("a segments-only chunk");
    assert_eq!(chunk.action_points(), []);
    assert_eq!(
        chunk.segments().first().expect("one segment").hash,
        0xCAFE_0002
    );
}

/// One bone with `count` rotation keys, every angle delta zero.
fn chunk_with_rotation_keys(count: u16, deltas: &[u8]) -> Vec<u8> {
    let mut bytes = header(BB9_FLAG_BONES, 0, 0);
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend(f32s([0.0; 3]));
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes.extend_from_slice(&count.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    for i in 0..count {
        bytes.push(time_byte(if i == 0 { 0 } else { 10 }, true));
    }
    bytes.extend_from_slice(deltas);
    bytes
}

#[test]
fn a_rotation_key_decodes_to_a_unit_quaternion() {
    // Three zero deltas: every angle word stays 0, so every angle is
    // exactly -pi and the basis is a half turn about each axis in turn.
    let bytes = chunk_with_rotation_keys(1, &[time_byte(0, false); 3]);
    let chunk = Bb9Chunk::parse(&bytes).expect("one rotation key");
    let keys = &chunk.bones().first().expect("one bone").keys;
    assert_eq!(keys.rotation.len(), 1);
    let quat = keys.rotation.first().expect("one key").rotation;
    let mag_sq = quat.iter().map(|c| c * c).sum::<f32>();
    assert!(
        (mag_sq - 1.0).abs() < 1e-5,
        "{quat:?} has magnitude^2 {mag_sq}"
    );
}

#[test]
fn the_angle_word_range_maps_exactly_onto_a_full_turn() {
    // 2*pi/65535, not 2*pi/65536: both endpoints are exact.
    let low = f32::from(0u16) * ANGLE_SCALE + ANGLE_BIAS;
    let high = f32::from(u16::MAX) * ANGLE_SCALE + ANGLE_BIAS;
    assert!((low + std::f32::consts::PI).abs() < 1e-6, "{low}");
    assert!((high - std::f32::consts::PI).abs() < 1e-4, "{high}");
}

#[test]
fn the_identity_angle_words_give_the_identity_rotation() {
    // The word that maps to angle 0 is 32767.5, which is not an integer;
    // 32768 is the nearest, so the rotation is near-identity rather than
    // exact. w near 1 and the vector part near zero is the check.
    let quat = quaternion_from_angle_words([32768; 3]);
    assert!(quat[3].abs() > 0.999_9, "{quat:?}");
    let vector_part = quat.iter().take(3).map(|c| c.abs()).fold(0.0f32, f32::max);
    assert!(vector_part < 1e-3, "{quat:?}");
}

/// `1 - 2(b*b + c*c)` and friends: the standard column-vector rotation
/// matrix of a unit quaternion `(x, y, z, w)`.
fn basis_of_quaternion(quat: [f32; 4]) -> [[f32; 3]; 3] {
    let [qx, qy, qz, qw] = quat;
    [
        [
            1.0 - 2.0 * (qy * qy + qz * qz),
            2.0 * (qx * qy - qw * qz),
            2.0 * (qx * qz + qw * qy),
        ],
        [
            2.0 * (qx * qy + qw * qz),
            1.0 - 2.0 * (qx * qx + qz * qz),
            2.0 * (qy * qz - qw * qx),
        ],
        [
            2.0 * (qx * qz - qw * qy),
            2.0 * (qy * qz + qw * qx),
            1.0 - 2.0 * (qx * qx + qy * qy),
        ],
    ]
}

/// `Rz(z) * Ry(y) * Rx(x)`, built straight from the three angle words --
/// an independent construction of what the decoder builds internally.
fn basis_of_angle_words(words: [u16; 3]) -> [[f32; 3]; 3] {
    let angle = |word: u16| f32::from(word) * ANGLE_SCALE + ANGLE_BIAS;
    let (sin_x, cos_x) = angle(words[0]).sin_cos();
    let (sin_y, cos_y) = angle(words[1]).sin_cos();
    let (sin_z, cos_z) = angle(words[2]).sin_cos();
    [
        [
            cos_y * cos_z,
            sin_x * sin_y * cos_z - cos_x * sin_z,
            cos_x * sin_y * cos_z + sin_x * sin_z,
        ],
        [
            cos_y * sin_z,
            sin_x * sin_y * sin_z + cos_x * cos_z,
            cos_x * sin_y * sin_z - sin_x * cos_z,
        ],
        [-sin_y, sin_x * cos_y, cos_x * cos_y],
    ]
}

#[test]
fn the_quaternion_reproduces_the_basis_it_came_from() {
    // The non-circular check on the axis assignment: rebuild
    // Rz(z)*Ry(y)*Rx(x) from the words, rebuild it from the quaternion by
    // the standard column-vector formula, and require all nine entries to
    // agree. The transpose would fail six of them.
    for words in [
        [1000u16, 2000, 3000],
        [40000, 5000, 60000],
        [0, 32768, 65535],
        [32768, 32768, 32768],
    ] {
        let from_quat = basis_of_quaternion(quaternion_from_angle_words(words));
        let from_euler = basis_of_angle_words(words);
        for (row, (left, right)) in from_quat.iter().zip(from_euler.iter()).enumerate() {
            for (col, (l, r)) in left.iter().zip(right.iter()).enumerate() {
                assert!(
                    (l - r).abs() < 1e-4,
                    "{words:?} basis[{row}][{col}]: {l} vs {r}"
                );
            }
        }
    }
}

#[test]
fn a_non_monotonic_key_stream_is_refused() {
    let mut bytes = header(BB9_FLAG_BONES, 0, 0);
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend(f32s([0.0; 3]));
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend_from_slice(&3u16.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    // 0, +50, then predicted 100 less 60 = 40 -- below its predecessor.
    bytes.push(time_byte(0, true));
    bytes.push(time_byte(50, true));
    bytes.push(time_byte(60, false));
    bytes.extend(f32s([0.0; 3]));
    bytes.extend(f32s([0.0; 3]));
    bytes.extend(f32s([0.0; 3]));

    assert!(matches!(
        Bb9Chunk::parse(&bytes),
        Err(AnimationError::TimesNotMonotonic { .. })
    ));
}

#[test]
fn every_truncation_of_a_full_chunk_is_refused_or_short() {
    // Nothing must panic, and nothing may report consuming more than it
    // was given.
    let mut full = header(BB9_FLAG_BONES | BB9_FLAG_PHASE_TIMING, 1, 1);
    full.extend_from_slice(&[0x11; 16]);
    full.extend_from_slice(&1u32.to_le_bytes());
    full.extend_from_slice(&0u32.to_le_bytes());
    full.extend(f32s([1.0, 2.0, 3.0]));
    full.extend_from_slice(&0u32.to_le_bytes());
    full.extend_from_slice(&1u16.to_le_bytes());
    full.extend_from_slice(&1u16.to_le_bytes());
    full.extend_from_slice(&1u16.to_le_bytes());
    full.push(time_byte(0, true));
    full.extend(f32s([1.0, 1.0, 1.0]));
    full.push(time_byte(0, true));
    full.extend_from_slice(&[time_byte(0, false); 3]);
    full.push(time_byte(0, true));
    full.extend(f32s([1.0, 1.0, 1.0]));
    full.extend_from_slice(&1u32.to_le_bytes());
    full.extend_from_slice(&50u32.to_le_bytes());
    full.push(3);
    full.extend_from_slice(&[0u8; 22]);

    assert!(Bb9Chunk::parse(&full).is_ok(), "the fixture must parse");
    for len in 0..full.len() {
        let short = full.get(..len).expect("a prefix");
        if let Ok(chunk) = Bb9Chunk::parse(short) {
            assert!(chunk.consumed_bytes() <= len);
        }
    }
}

mod properties {
    use super::super::Bb9Chunk;

    quickcheck::quickcheck! {
        /// No byte sequence makes `parse` panic, and a chunk never
        /// reports consuming more than it was given or yielding more
        /// records than the input could hold.
        fn qc_parse_never_panics(bytes: Vec<u8>) -> bool {
            let len = bytes.len();
            match Bb9Chunk::parse(&bytes) {
                Ok(chunk) => {
                    chunk.consumed_bytes() <= len
                        && chunk.bones().len().saturating_mul(22) <= len
                        && chunk.action_points().len().saturating_mul(24) <= len
                        && chunk.segments().len().saturating_mul(22) <= len
                }
                Err(_) => true,
            }
        }

        /// A valid header followed by arbitrary bytes drives every
        /// section, every count and every VLE run without panicking.
        fn qc_parse_never_panics_with_valid_header(flags: u32, cylinders: u8, segments: u8, tail: Vec<u8>) -> bool {
            let mut buf = Vec::new();
            for word in [
                0x26u32,
                0,
                flags,
                0,
                0,
                u32::from(cylinders),
                u32::from(segments),
                0,
                0,
                0,
                0,
            ] {
                buf.extend_from_slice(&word.to_le_bytes());
            }
            buf.extend(tail);
            let len = buf.len();
            match Bb9Chunk::parse(&buf) {
                Ok(chunk) => {
                    chunk.consumed_bytes() <= len
                        && chunk.bounding_cylinders().len() == usize::from(cylinders) * 16
                        && chunk.bones().iter().all(|b| {
                            b.keys.translation.len() <= len
                                && b.keys.rotation.len() <= len
                                && b.keys.scale.len() <= len
                        })
                }
                Err(_) => true,
            }
        }

        /// Every decoded rotation key is a unit quaternion, whatever the
        /// input.
        fn qc_rotations_are_unit(bytes: Vec<u8>) -> bool {
            match Bb9Chunk::parse(&bytes) {
                Ok(chunk) => chunk.bones().iter().all(|bone| {
                    bone.keys.rotation.iter().all(|key| {
                        let q = key.rotation;
                        let mag_sq =
                            q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3];
                        (1.0 - mag_sq).abs() < 0.1
                    })
                }),
                Err(_) => true,
            }
        }

        /// Every decoded track is in non-decreasing time order.
        fn qc_key_times_are_ordered(bytes: Vec<u8>) -> bool {
            match Bb9Chunk::parse(&bytes) {
                Ok(chunk) => chunk.bones().iter().all(|bone| {
                    bone.keys.translation.windows(2).all(|w| w[0].tick <= w[1].tick)
                        && bone.keys.rotation.windows(2).all(|w| w[0].tick <= w[1].tick)
                        && bone.keys.scale.windows(2).all(|w| w[0].tick <= w[1].tick)
                }),
                Err(_) => true,
            }
        }
    }
}
