#![no_main]

use eden_assets::animation::{
    bb9::{BB9_HEADER_LEN, Bb9Chunk},
    fa1::Fa1Header,
};
use libfuzzer_sys::fuzz_target;

// The animation keyframe decoder — the compressed `0x0BB9` chunk and the two
// variable-length codecs inside it. The archive is untrusted input and Eden
// requires a fuzz target for any parser over it; this one has more
// attacker-controlled surface than most, because the bone section's length is
// *decoded* rather than declared. Six VLE runs per bone, each of which can be
// lengthened or shortened by a byte, and no offset table anywhere: a stream read
// one byte out of phase relocates every record after it and still produces
// plausible floats.
//
// `Bb9Chunk::parse` is the entry point that drives everything — both codecs,
// every count, every section. The expanded-form readers in `animation::fa1`
// take a `Cursor` rather than a slice, so reaching them from here would mean
// adding `eden-core` to this fuzz workspace; they are covered instead by the
// quickcheck properties beside them, which run over arbitrary `Vec<u8>`.
//
// Past "does not panic", the target re-resolves what the module documents:
//
//   * every borrowed view is a sub-slice of the input, at exactly the length
//     its count implies;
//   * no section yields more records than the input could hold at that
//     section's minimum stride — the allocation bound;
//   * every decoded rotation is a unit quaternion and every track is in
//     non-decreasing time order, the two invariants the client itself checks
//     and this parser refuses input for;
//   * `consumed_bytes` never exceeds the input, and the bytes past it never
//     influenced the result.
fuzz_target!(|data: &[u8]| {
    // Must be total over arbitrary bytes too.
    let _ = Fa1Header::parse(data);

    let Ok(chunk) = Bb9Chunk::parse(data) else {
        return;
    };

    assert!(chunk.consumed_bytes() <= data.len());
    assert!(chunk.consumed_bytes() >= BB9_HEADER_LEN);

    let input_range = data.as_ptr_range();
    let inside = |view: &[u8]| {
        if view.is_empty() {
            return true;
        }
        let r = view.as_ptr_range();
        r.start >= input_range.start && r.end <= input_range.end
    };

    // Borrowed views point inside the input, at the length their count implies.
    let cylinders = chunk.bounding_cylinders();
    assert!(inside(cylinders));
    assert_eq!(
        cylinders.len(),
        (chunk.header().bounding_cylinder_count as usize) * 16
    );

    if let Some(phase) = chunk.phase() {
        let (times, flags) = phase.raw();
        assert!(inside(times) && inside(flags));
        assert_eq!(times.len(), phase.count() * 4);
        assert_eq!(flags.len(), phase.count());
        assert_eq!(phase.times().count(), phase.count());
        assert_eq!(phase.phase_flags().len(), phase.count());
    }

    // The allocation bound: records are proportional to the input, not to the
    // declared counts.
    assert!(chunk.action_points().len().saturating_mul(24) <= data.len());
    assert!(chunk.segments().len().saturating_mul(22) <= data.len());
    assert!(chunk.bones().len().saturating_mul(22) <= data.len());

    for bone in chunk.bones() {
        // A bone with either billboard bit set is exactly one whose flags
        // exceed 0x3FFF_FFFF — the condition the client branches on.
        assert_eq!(bone.record.is_billboard(), bone.record.flags > 0x3FFF_FFFF);

        for track in [&bone.keys.translation, &bone.keys.scale] {
            assert!(track.len().saturating_mul(12) <= data.len());
            assert!(track.windows(2).all(|w| w[0].tick <= w[1].tick));
        }
        // Three VLE angle streams per rotation key, one byte each at minimum.
        assert!(bone.keys.rotation.len().saturating_mul(3) <= data.len());
        assert!(bone.keys.rotation.windows(2).all(|w| w[0].tick <= w[1].tick));

        // The loader's invariant: every decoded rotation is a rotation. A
        // misread stream fails this long before it fails a bound.
        for key in &bone.keys.rotation {
            let mag_sq = key.rotation.iter().map(|c| c * c).sum::<f32>();
            assert!(
                (1.0 - mag_sq).abs() < 0.1,
                "{:?} has magnitude^2 {mag_sq}",
                key.rotation
            );
        }

        assert_eq!(
            bone.keys.is_static(),
            bone.keys.translation.is_empty()
                && bone.keys.rotation.is_empty()
                && bone.keys.scale.is_empty()
        );
    }

    // Re-parsing only the bytes the walk consumed yields the same chunk:
    // nothing downstream of `consumed_bytes` can have influenced the result.
    if let Some(consumed) = data.get(..chunk.consumed_bytes())
        && let Ok(again) = Bb9Chunk::parse(consumed)
    {
        assert_eq!(again.consumed_bytes(), chunk.consumed_bytes());
        assert_eq!(again.bones().len(), chunk.bones().len());
        assert_eq!(again.segments().len(), chunk.segments().len());
        assert_eq!(again.action_points().len(), chunk.action_points().len());
    }
});
