#![no_main]

use eden_assets::animation::constant_anim::{
    CONSTANT_COLOUR, CONSTANT_SCALAR, CONSTANT_SEQUENCE_TIME, read_constant_tracks,
};
use libfuzzer_sys::fuzz_target;

// A skeleton's shader-constant and colour-ramp tracks, read out of an expanded
// `0x0FA1` over the archive bytes: the partial-skeleton walk locates each
// section from header counts, with no offsets, and a key count is a `u32`
// from the file. A read that succeeds must hold no more keys than the bytes
// back, keep every track's ticks and values parallel, and evaluate at any
// clock without a panic -- a byte or colour constant always inside `0..=1`,
// since the evaluator divides a truncated byte by 255.
fuzz_target!(|data: &[u8]| {
    let Some(tracks) = read_constant_tracks(data) else {
        return;
    };
    // Each record is an 8-byte header and its keys: a tick and a value.
    let mut backed = 0_usize;
    let mut add = |keys: usize, values: usize, value_len: usize| {
        assert_eq!(keys, values, "ticks and values are parallel");
        backed = backed
            .saturating_add(8)
            .saturating_add(keys.saturating_mul(4_usize.saturating_add(value_len)));
    };
    for t in &tracks.colours {
        add(t.ticks.len(), t.colours.len(), 4);
    }
    for t in &tracks.floats {
        add(t.ticks.len(), t.values.len(), 4);
    }
    for t in &tracks.bytes {
        add(t.ticks.len(), t.values.len(), 1);
    }
    for t in &tracks.coord4fs {
        add(t.ticks.len(), t.values.len(), 16);
    }
    assert!(
        backed <= data.len(),
        "{backed} bytes of tracks in {}",
        data.len()
    );

    for clock in [0, CONSTANT_SEQUENCE_TIME] {
        for (kind, len) in [
            (0, tracks.coord4fs.len()),
            (CONSTANT_COLOUR, tracks.colours.len()),
            (CONSTANT_SCALAR, tracks.floats.len()),
            (CONSTANT_SCALAR | CONSTANT_COLOUR, tracks.bytes.len()),
        ] {
            let flags = kind | clock;
            for index in 0..=len {
                for (global, sequence) in [(0, 0), (1, i32::MIN), (u64::MAX, i32::MAX), (450, 350)]
                {
                    let value = tracks.value(flags, index, global, sequence);
                    if index == len {
                        assert!(value.is_none());
                    }
                    if kind & CONSTANT_COLOUR != 0
                        && let Some(v) = value
                    {
                        assert!(v.iter().all(|c| (0.0..=1.0).contains(c)), "{v:?}");
                    }
                }
            }
        }
    }
});
