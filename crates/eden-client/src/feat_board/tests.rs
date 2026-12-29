use super::*;

fn row(score: u32) -> FeatRow {
    FeatRow {
        score,
        name: "Party".encode_utf16().collect(),
        ..FeatRow::default()
    }
}

fn scores(t: &FeatTable, feat: u16, cycle: u8) -> Vec<u32> {
    t.rows(feat, cycle).map(|r| r.score).collect()
}

/// Rows land in their slots and list up to the first gap; a later batch
/// (rows after a finalize) replaces the old rows; a finalize with no row
/// since the last one empties the batch.
///
/// Fails when the old rows stay on the first row after a finalize (the
/// `finalized` clear in `add`).
#[test]
fn a_feat_batch_replaces_the_last_and_lists_to_the_first_gap() {
    let mut t = FeatTable::default();
    t.add(5, 1, 1, row(20));
    t.add(5, 1, 0, row(10));
    t.add(5, 1, 3, row(40));
    assert_eq!(scores(&t, 5, 1), [10, 20], "slot 2 is empty");
    assert!(t.finalize(5, 1, 1000));
    t.add(5, 1, 0, row(11));
    assert!(t.finalize(5, 1, 2000));
    assert_eq!(scores(&t, 5, 1), [11], "the new batch only");
    assert!(t.finalize(5, 1, 3000));
    assert_eq!(scores(&t, 5, 1), Vec::<u32>::new(), "an empty batch");
    assert!(!t.finalize(6, 1, 3000), "an unknown batch does nothing");
    assert_eq!(scores(&t, 5, 0), Vec::<u32>::new(), "cycles are apart");
}

/// A request within 59999 ms of the batch's finalize is answered from it;
/// later, or never finalized, it is sent.
#[test]
fn a_feat_request_within_the_minute_uses_the_cache() {
    let mut t = FeatTable::default();
    assert_eq!(t.request(9, 0, 0), Request::Send);
    t.add(9, 0, 0, row(1));
    assert_eq!(t.request(9, 0, 10), Request::Send, "not finalized yet");
    assert!(t.finalize(9, 0, 100_000));
    assert_eq!(t.request(9, 0, 100_000 + CACHE_MS), Request::Cached);
    assert_eq!(t.request(9, 0, 100_000 + CACHE_MS + 1), Request::Send);
    t.clear();
    assert_eq!(t.request(9, 0, 100_001), Request::Send);
}
