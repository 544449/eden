#![no_main]

use eden_assets::map::{ShoreChunk, WaterChunk};
use libfuzzer_sys::fuzz_target;

// `Water` and `Shore`, the two chunks in this module that are parsed **with a
// sibling chunk**: water against its `0x2100_0006` noise-texture table, shore
// against its `0x2100_0010` foam table. Neither table is validated by the
// chunk that names it, so the two inputs are split out of the fuzz data
// independently — a target that fed the same bytes to both would never reach
// the case the format actually has, where the payload is well-formed and the
// table is not.
//
// `Shore` is where the borrowed data lives: each chain keeps a `&[u8]` run of
// `point_count` 8-byte points, and the client's own 32-bit `index * 8` wraps
// there. `point`, `points` and `bounds` all walk that run, so they are swept
// rather than left unread — an over-read of the borrowed payload surfaces in
// the sweep, not in `parse`.
fuzz_target!(|data: &[u8]| {
    let Some((&selector, rest)) = data.split_first() else {
        return;
    };
    // A two-byte length prefix splits the payload from its sibling table.
    let Some((prefix, body)) = rest.split_at_checked(2) else {
        return;
    };
    let split = usize::from(u16::from_le_bytes([prefix[0], prefix[1]])).min(body.len());
    let (payload, table) = body.split_at(split);

    if selector & 1 == 0 {
        // `Water`'s data payload can never fail — a malformed one is reported
        // in `header`, not returned as an error — so every error path here is
        // the noise table's, which is the parser worth reaching.
        if let Ok(water) = WaterChunk::parse(payload, table) {
            assert_eq!(water.noise_textures.len(), 32);
        }
        return;
    }

    // `None` is the retail shape for a map with no chains, and it is not the
    // same input as an empty table: an absent table makes every texture index
    // out of range, a zero-length one makes the same indices fail a different
    // check. Both arms are reachable.
    let foam = if selector & 2 == 0 { Some(table) } else { None };
    let Ok(chunk) = ShoreChunk::parse(payload, foam) else {
        return;
    };

    assert!(chunk.consumed_bytes <= payload.len());

    for chain in &chunk.chains {
        let count = chain.point_count();
        assert!(count > 0, "an empty chain is refused at parse");
        // The run is bounded by the payload, so the chain count cannot be
        // sized from the raw `u32`.
        assert!(
            count.saturating_mul(8) <= payload.len(),
            "{count} points cannot fit in {} bytes",
            payload.len()
        );

        // Every index the count admits must resolve, and the first one past
        // it must not.
        // Compared bitwise: the points are arbitrary `f32` bit patterns out
        // of the file, so `NaN != NaN` would make an equality here fail on a
        // chain the parser handled correctly.
        let collected: Vec<[f32; 2]> = chain.points().collect();
        assert_eq!(collected.len(), count);
        for (i, point) in collected.iter().enumerate() {
            let indexed = chain.point(i).expect("an in-range point must resolve");
            assert_eq!(indexed[0].to_bits(), point[0].to_bits());
            assert_eq!(indexed[1].to_bits(), point[1].to_bits());
        }
        assert!(chain.point(count).is_none());
        assert!(chain.point(usize::MAX).is_none());

        // `bounds` folds the whole run and must be total over arbitrary
        // float bits, NaN included.
        let b = chain.bounds();
        assert_eq!(b.len(), 4);
    }

    // Every chain's texture index was checked against the table at parse.
    assert!(chunk.foam_textures.len() <= u32::MAX as usize);
});
