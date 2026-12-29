#![no_main]

use eden_assets::model::{
    GEOSET_COUNT_MAX, GroupIndex, Lod, MIN_GEOSET_LEN, VertexSemantic, geoset_count, Geosets,
};
use libfuzzer_sys::fuzz_target;

// The FFNA geoset array — the model-geometry walk. Four attacker-controlled
// counts multiply against an attacker-controlled vertex stride, and the format
// has no offset table, so every position is the sum of the lengths before it:
// a size term that is wrong by one silently relocates every later record
// rather than failing. That is the surface.
//
// Past "does not panic", the target re-resolves what the module documents as
// bounded, because that is where an out-of-range read would surface rather
// than in the walk itself:
//
//   * every borrowed view is a sub-slice of the input, and the vertex block is
//     exactly `vertex_count * stride` — the product the module bounds;
//   * the walk never claims more records than the input could hold at the
//     minimum geoset size, which is the allocation bound;
//   * `transforms_of` resolves for every group the table declares, and the
//     slices partition the flattened id list exactly;
//   * `check_group_indices` agrees with an independent scan of the same
//     vertices, in both directions.
fuzz_target!(|data: &[u8]| {
    // Chunk-header path: must be total over arbitrary bytes too.
    let _ = geoset_count(data);

    let Some((&count_byte, array)) = data.split_first() else {
        return;
    };
    let count = u32::from(count_byte);

    // This read `assert!(count <= GEOSET_COUNT_MAX, "a u8 cannot exceed the
    // cap")`. It is FALSE, by exactly one: the cap is `0xFE` and a byte reaches
    // `0xFF`, so the single counterexample is `count_byte == 0xFF`.
    //
    // The contract worth asserting is the one the cap exists for: an over-cap
    // count is REFUSED rather than walked.
    if count > GEOSET_COUNT_MAX {
        assert!(
            Geosets::new(array, count).is_err(),
            "a count above GEOSET_COUNT_MAX must be refused, not walked"
        );
        return;
    }

    let Ok(walker) = Geosets::new(array, count) else {
        return;
    };
    let mut walked = 0usize;
    let mut geosets = Vec::new();
    let mut cursor = walker;
    while let Some(item) = cursor.next() {
        let Ok(geoset) = item else { break };
        walked += 1;
        geosets.push(geoset);
    }

    // Taken AFTER the loop, not inside the `Ok` arm. `Geosets`' walk is
    // terminal on error and the cursor has already advanced when the error is
    // produced, so an in-loop assignment is stale on exactly the path the
    // fuzzer reaches first -- `left: 0, right: 2`, within two inputs on two
    // seeds. The cursor never runs past its input, and that is the property.
    let consumed = cursor.consumed_bytes();
    assert!(consumed <= array.len());

    // There was an `assert_eq!(consumed + cursor.remaining(), array.len())`
    // here. It is a TAUTOLOGY and is deliberately not repaired: `consumed_bytes`
    // is `Cursor::position` and `remaining` is `len - pos`, so it holds for any
    // cursor over any buffer and re-states the type's invariant rather than
    // anything about the format. The property the module docs claim -- that a
    // wrong size term leaves the walk "finishing in the wrong place" -- is about
    // `remaining() == 0` after a COMPLETE walk, and that is not assertable here:
    // `Geosets` stops after `count` records, so a valid walk over attacker-chosen
    // bytes may legitimately leave a trailing remainder. Restoring a check worth
    // having is an `eden-assets` design question, not a harness one.

    // The allocation bound: records walked are proportional to the input, not
    // to the declared count.
    assert!(
        walked.saturating_mul(MIN_GEOSET_LEN) <= array.len(),
        "{walked} geosets cannot fit in {} bytes",
        array.len()
    );

    let array_range = array.as_ptr_range();
    for geoset in &geosets {
        // Every borrowed view points inside the input.
        for view in [
            geoset.vertex_bytes(),
            geoset.index_bytes(),
            geoset.seam_bytes(),
        ] {
            if !view.is_empty() {
                let r = view.as_ptr_range();
                assert!(r.start >= array_range.start && r.end <= array_range.end);
            }
        }

        let stride = usize::from(geoset.layout().stride().get());
        assert_eq!(
            geoset.vertex_bytes().len(),
            (geoset.vertex_count() as usize) * stride
        );
        assert_eq!(geoset.index_bytes().len() % 2, 0);
        assert_eq!(geoset.indices().count() * 2, geoset.index_bytes().len());
        assert_eq!(geoset.seam_bytes().len() % 12, 0);

        // Every declared LOD range lies inside the index list, which is what
        // the dedup rule has to preserve to be self-consistent.
        let total = geoset.indices().count() as u64;
        for lod in [Lod::L0, Lod::L1, Lod::L2] {
            let range = geoset.lod_range(lod);
            assert!(range.start <= range.end);
            assert!(u64::from(range.end) <= total, "{range:?} past {total}");
        }

        // The group tables partition exactly: each group resolves, the slices
        // are contiguous, and together they cover every id.
        let groups = geoset.groups();
        assert_eq!(groups.group_count() as usize, groups.transform_counts().len());
        let mut covered = 0usize;
        for g in 0..groups.group_count() {
            let slice = groups
                .transforms_of(GroupIndex(g))
                .expect("a declared group must resolve");
            assert!((1..=4).contains(&slice.len()));
            assert_eq!(slice.len(), usize::from(groups.transform_counts()[g as usize]));
            covered += slice.len();
        }
        assert_eq!(covered, groups.transform_ids().len());
        assert!(groups.transforms_of(GroupIndex(groups.group_count())).is_none());

        // `check_group_indices` must agree with a direct scan, in both
        // directions.
        let has_group = geoset.layout().has(VertexSemantic::Group);
        let mut expect_ok = true;
        if has_group {
            let mut previous = 0u32;
            for v in 0..geoset.vertex_count() {
                let Some(GroupIndex(group)) = geoset.group_of_vertex(v) else {
                    break;
                };
                if group >= groups.group_count() || group < previous {
                    expect_ok = false;
                    break;
                }
                previous = group;
            }
        }
        assert_eq!(
            geoset.check_group_indices().is_ok(),
            expect_ok,
            "check_group_indices disagrees with a direct scan"
        );

        // Out-of-range vertices report absence rather than reading past the
        // block.
        assert!(geoset.group_of_vertex(geoset.vertex_count()).is_none());
        assert!(geoset.group_of_vertex(u32::MAX).is_none());
    }
});
