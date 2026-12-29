#![allow(
    clippy::expect_used,
    clippy::float_cmp,
    clippy::indexing_slicing,
    reason = "fixtures; the compared values are exact"
)]

use super::{
    CONSTANT_COLOUR, CONSTANT_SCALAR, CONSTANT_SEQUENCE_TIME, ConstantTrack, ConstantTracks, Track,
    parse, read_constant_tracks,
};

fn tracks() -> ConstantTracks {
    ConstantTracks {
        floats: vec![Track {
            id: 7,
            ticks: vec![0, 100, 300],
            values: vec![0.0, 1.0, 3.0],
        }],
        bytes: vec![Track {
            id: 8,
            ticks: vec![0, 100],
            values: vec![0, 255],
        }],
        coord4fs: vec![Track {
            id: 9,
            ticks: vec![0, 100],
            values: vec![[0.0; 4], [1.0, 2.0, 3.0, 4.0]],
        }],
        ..ConstantTracks::default()
    }
}

/// **The flags pick the table and the record's id the track**: bit 1 float,
/// bits 1+2 byte, neither four floats, bit 2 colour. Fails on the bits swapped;
/// the link by position, not id.
#[test]
fn the_flags_pick_the_table_and_the_id_the_track() {
    let t = tracks();
    assert_eq!(ConstantTrack::of(0), ConstantTrack::Coord4f);
    assert_eq!(ConstantTrack::of(CONSTANT_COLOUR), ConstantTrack::Colour);
    assert_eq!(ConstantTrack::of(CONSTANT_SCALAR), ConstantTrack::Float);
    assert_eq!(
        ConstantTrack::of(CONSTANT_SCALAR | CONSTANT_COLOUR),
        ConstantTrack::Byte
    );
    assert_eq!(t.link(CONSTANT_SCALAR, 7), Some(0));
    assert_eq!(t.link(CONSTANT_SCALAR, 9), None);
    assert_eq!(t.link(0, 9), Some(0));
}

/// **The lerps**: a float replicated, a byte truncated `/255`, four floats per
/// component; the global clock wraps by the key span, the sequence time does
/// not. Fails on no wrap; the byte rounded; the clamp past the last key
/// missing.
#[test]
fn the_values_lerp_as_the_client() {
    let t = tracks();
    assert_eq!(t.value(CONSTANT_SCALAR, 0, 200, 0), Some([2.0; 4]));
    assert_eq!(
        t.value(CONSTANT_SCALAR, 0, 500, 0),
        Some([2.0; 4]),
        "wraps at 300"
    );
    assert_eq!(
        t.value(CONSTANT_SCALAR | CONSTANT_SEQUENCE_TIME, 0, 0, 500),
        Some([3.0; 4])
    );
    let byte = t
        .value(CONSTANT_SCALAR | CONSTANT_COLOUR, 0, 50, 0)
        .expect("a byte track");
    assert_eq!(byte, [127.0 / 255.0; 4], "127.5 truncates");
    assert_eq!(t.value(0, 0, 50, 0), Some([0.5, 1.0, 1.5, 2.0]));
}

/// The record walk uses the section's bytes exactly: ticks first, then the
/// values.
#[test]
fn a_section_parses_ticks_then_values() {
    let mut bytes = Vec::new();
    for w in [5_u32, 2, 0, 10] {
        bytes.extend_from_slice(&w.to_le_bytes());
    }
    bytes.extend_from_slice(&1.5_f32.to_le_bytes());
    bytes.extend_from_slice(&2.5_f32.to_le_bytes());
    let floats = parse(1, &bytes, 4, |b| {
        Some(f32::from_le_bytes(b.try_into().ok()?))
    })
    .expect("parses");
    assert_eq!(floats[0].id, 5);
    assert_eq!(floats[0].ticks, [0, 10]);
    assert_eq!(floats[0].values, [1.5, 2.5]);
    assert!(parse(1, &bytes[..20], 4, |_| Some(0.0)).is_none());
}

/// **The global clock wraps on the span and the phase is used as it is, not
/// offset by the first key**: keys at 100, 200 and 400 (span 300), so `% span`,
/// `first + % span` and `% last` all differ. At 450 the phase is 150, half way
/// from the first key to the second; at 350 it is 50, before the first key, so
/// the first value holds. Fails on: `first + global % span` (2.5, then 1.5);
/// `global % last` (1.0, then 3.5).
#[test]
fn the_clock_wraps_on_the_span_from_a_first_key_past_zero() {
    let t = ConstantTracks {
        floats: vec![Track {
            id: 1,
            ticks: vec![100, 200, 400],
            values: vec![1.0, 2.0, 4.0],
        }],
        ..ConstantTracks::default()
    };
    assert_eq!(t.value(CONSTANT_SCALAR, 0, 450, 0), Some([1.5; 4]));
    assert_eq!(t.value(CONSTANT_SCALAR, 0, 350, 0), Some([1.0; 4]));
}

/// **The module docs' allocation bound: an empty record's [`Track`] is at most
/// seven times its 8-byte header.** Fails on a field added to `Track` that
/// breaks the documented bound.
#[test]
fn a_track_is_at_most_seven_headers() {
    assert!(size_of::<Track<[f32; 4]>>() <= 7 * super::HEADER_LEN);
}

/// An expanded `0x0FA1` with one record in every section the walk locates:
/// a texture animation, a colour ramp, a cloud scale ramp, and a float, a
/// byte and a four-float track.
fn every_section() -> Vec<u8> {
    let mut out = vec![0_u8; 0x58];
    out[0x48..0x4C].copy_from_slice(&1_u32.to_le_bytes());
    out[0x50..0x52].copy_from_slice(&1_u16.to_le_bytes());
    out[0x54..0x58].copy_from_slice(&[1, 1, 1, 1]);
    // The texture animation: a 0x14-byte record, then one translate key.
    out.extend_from_slice(&[0; 0x14]);
    out.extend_from_slice(&[1, 0, 0, 0]);
    out.extend_from_slice(&[0; 0x10]);
    // `{id, n = 2, ticks[2], values[2]}`; the two values take 8, 8, 8, 2 and
    // 32 bytes.
    for (id, values_len) in [(3_u32, 8_u8), (4, 8), (7, 8), (8, 2), (9, 32)] {
        for w in [id, 2, 0, 100] {
            out.extend_from_slice(&w.to_le_bytes());
        }
        out.extend(0..values_len);
    }
    out
}

/// **Once the partial-skeleton walk accepts a chunk, every section decodes**:
/// each reader skips a section with the same header length and key stride it
/// parses with, so one malformed section cannot drop the others below the walk;
/// a malformation fails the walk, and every section with it. Mutants: every
/// byte set to eleven values, every truncation, one trailing byte. Both
/// populations must be non-empty, so "everything passes" and "everything fails"
/// both fail the test. Fails on a parser's stride drifting from the walk's (a
/// colour key read as 9 bytes; a float value as 5).
#[test]
fn every_section_decodes_once_the_walk_accepts_the_chunk() {
    use crate::animation::{cloud_scale, color_anim, merge, tex_anim};
    let fa1 = every_section();
    // Each reader decoded, and the constant tables hold every record the
    // header counts.
    let sections = |m: &[u8]| {
        let counts = merge::constant_anim_sections(m).zip(merge::color_anim_section(m));
        let constants =
            counts
                .zip(read_constant_tracks(m))
                .is_some_and(|(([f, b, c], colours), t)| {
                    [
                        t.colours.len(),
                        t.floats.len(),
                        t.bytes.len(),
                        t.coord4fs.len(),
                    ] == [colours.0, f.0, b.0, c.0]
                });
        [
            tex_anim::read_tex_anims(m).is_some(),
            color_anim::read_color_anims(m).is_some(),
            cloud_scale::read_cloud_scale_anims(m).is_some(),
            constants,
        ]
    };
    assert_eq!(sections(&fa1), [true; 4], "the fixture walks");
    let (mut walked, mut refused) = (0, 0);
    let mut check = |m: &[u8]| {
        let walk = merge::read_partial(m).is_some();
        assert_eq!(sections(m), [walk; 4], "mutant {m:02x?}");
        if walk {
            walked += 1;
        } else {
            refused += 1;
        }
    };
    for at in 0..fa1.len() {
        for v in [0_u8, 1, 2, 3, 4, 5, 8, 0x10, 0x7F, 0x80, 0xFF] {
            let mut m = fa1.clone();
            m[at] = v;
            check(&m);
        }
    }
    for len in 0..fa1.len() {
        check(&fa1[..len]);
    }
    let mut long = fa1.clone();
    long.push(0);
    check(&long);
    assert!(
        walked > 0 && refused > 0,
        "{walked} walked, {refused} refused"
    );
}
