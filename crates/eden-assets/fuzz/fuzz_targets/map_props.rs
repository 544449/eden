#![no_main]

use eden_assets::map::PropsChunk;
use eden_assets::map::props::{HEADER_LEN, PROP_RECORD_HEAD_LEN};
use libfuzzer_sys::fuzz_target;

// The `Props` chunk (`baseId 4`) — authored prop instances, variable-length
// records behind a `u16` count and a `u32` array size the parser deliberately
// does not trust.
//
// Two surfaces past the walk itself. The decoded record is *wider* than its
// on-disk form, so the allocation bound is the one to hold: a successful parse
// must never claim more records than the payload could hold at the minimum
// record size. And `filename_index` comes straight off disk and indexes a
// table living in a sibling chunk — `check_filename_indices` is the check that exists to stop that,
// so the target runs it against a table length taken from the input and
// asserts its verdict matches an independent scan.
fuzz_target!(|data: &[u8]| {
    let Ok(chunk) = PropsChunk::parse(data) else {
        return;
    };

    assert!(chunk.consumed_bytes <= data.len());

    // The allocation bound: `props.len()` is proportional to the input, not
    // to the declared `u16`.
    assert!(
        chunk
            .props
            .len()
            .saturating_mul(PROP_RECORD_HEAD_LEN)
            .saturating_add(HEADER_LEN)
            <= data.len(),
        "{} records cannot fit in {} bytes",
        chunk.props.len(),
        data.len()
    );

    // `check_filename_indices` must agree with a direct scan for every table
    // length in the interesting neighbourhood: 0, and one either side of the
    // largest index present.
    let max_index = chunk
        .props
        .iter()
        .map(|p| usize::from(p.filename_index))
        .max();
    let mut table_lens = vec![0usize];
    if let Some(max) = max_index {
        table_lens.push(max);
        table_lens.push(max.saturating_add(1));
        table_lens.push(max.saturating_add(2));
    }
    for len in table_lens {
        let all_fit = chunk
            .props
            .iter()
            .all(|p| usize::from(p.filename_index) < len);
        assert_eq!(
            chunk.check_filename_indices(len).is_ok(),
            all_fit,
            "check_filename_indices({len}) disagrees with a direct scan"
        );
    }

    // The orthonormality accessors read the stored basis and derive the third
    // axis; they must be total over arbitrary float bit patterns, NaN and the
    // infinities included.
    for prop in &chunk.props {
        let c = prop.basis_c();
        assert_eq!(c.len(), 3);
        let err = prop.basis_error();
        let _ = prop.is_orthonormal(err.max(0.0));
        let _ = prop.is_orthonormal(f32::NAN);
    }
});
