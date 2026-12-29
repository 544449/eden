use super::*;

/// A section of one record: `id`, then `(tick, b g r a)` keys.
fn section(id: u32, keys: &[(i32, [u8; 4])]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&u32::try_from(keys.len()).unwrap().to_le_bytes());
    for (tick, _) in keys {
        out.extend_from_slice(&tick.to_le_bytes());
    }
    for (_, colour) in keys {
        out.extend_from_slice(colour);
    }
    out
}

/// The ticks come before the colours, and the id is the header's first word.
///
/// Fails on an interleaved (tick, colour) key read or the id and count swapped.
#[test]
fn a_record_is_its_ticks_then_its_colours() {
    let bytes = section(0xABCD, &[(0, [1, 2, 3, 4]), (100, [5, 6, 7, 8])]);
    let anims = parse_section(1, &bytes).unwrap();
    assert_eq!(
        anims,
        vec![ColorAnim {
            id: 0xABCD,
            ticks: vec![0, 100],
            colours: vec![[1, 2, 3, 4], [5, 6, 7, 8]],
        }]
    );
    assert_eq!(parse_section(1, &bytes[..bytes.len() - 1]), None);
    assert_eq!(parse_section(2, &bytes), None);
}

/// The colour interpolation: held before the first key and after the last,
/// linear and truncated between, and only alpha takes the opacity.
///
/// Fails on rounding instead of truncating (127.5 -> 128), on scaling RGB by
/// the opacity, or on a wrapped rather than held end.
#[test]
fn the_ramp_holds_its_ends_and_truncates_between() {
    let anim = ColorAnim {
        id: 1,
        ticks: vec![100, 200],
        colours: vec![[0, 0, 0, 0], [255, 255, 255, 200]],
    };
    assert_eq!(anim.sample(50, 1.0), Some([0, 0, 0, 0]));
    assert_eq!(anim.sample(150, 1.0), Some([127, 127, 127, 100]));
    assert_eq!(anim.sample(150, 0.5), Some([127, 127, 127, 50]));
    assert_eq!(anim.sample(500, 1.0), Some([255, 255, 255, 200]));
    let one = ColorAnim {
        id: 1,
        ticks: vec![0],
        colours: vec![[9; 4]],
    };
    assert_eq!(one.sample(0, 1.0), None);
}

/// **A ramp whose first key is past zero wraps on the span and samples the
/// phase as it is**: keys at 100, 200 and 400 (span 300), so `% span`,
/// `first + % span` and `% last` all differ. At 450 the phase is 150, half
/// way from the first key to the second; at 350 it is 50, before the first
/// key, so the first colour holds.
///
/// Fails on `first + ticks % span` (250, then 150) and on `% last` (50, then
/// 350).
#[test]
fn a_ramp_from_a_first_key_past_zero_wraps_on_the_span() {
    let anim = ColorAnim {
        id: 1,
        ticks: vec![100, 200, 400],
        colours: vec![[0; 4], [100; 4], [200; 4]],
    };
    assert_eq!(anim.phase(450), 150);
    assert_eq!(anim.sample(anim.phase(450), 1.0), Some([50; 4]));
    assert_eq!(anim.phase(350), 50);
    assert_eq!(anim.sample(anim.phase(350), 1.0), Some([0; 4]));
}
