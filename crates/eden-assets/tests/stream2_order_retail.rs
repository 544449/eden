//! Every stream-2 container in the user's archive lists its chunks as a
//! subsequence of [`STREAM2_ORDER`]: the order Eden emits a model's stream 2
//! in is one every retail container agrees with.
//!
//! `#[ignore]`d: it walks the whole retail archive. `EDEN_GAME_DAT` names it;
//! `EDEN_REQUIRE_GAME_DAT=1` turns a skip into a failure.
//!
//! ```text
//! cargo test -p eden-assets --test all -- stream2_order_retail:: --ignored --nocapture
//! ```

use std::collections::BTreeSet;

use eden_assets::map::MapChunks;
use eden_assets::model::bloat::STREAM2_ORDER;
use eden_container::legacy::LegacyArchive;

use crate::common::announce_skip;

/// Whether `ids` appear in `order`'s order, each at most once.
fn is_subsequence(ids: &[u32], order: &[u32]) -> bool {
    let mut rest = order.iter();
    ids.iter().all(|id| rest.any(|o| o == id))
}

#[test]
fn the_subsequence_test_keeps_order_and_refuses_repeats() {
    assert!(is_subsequence(&[4000, 4009, 4001], &STREAM2_ORDER));
    assert!(is_subsequence(&[4006, 4001, 4008], &STREAM2_ORDER));
    assert!(is_subsequence(&[], &STREAM2_ORDER));
    assert!(!is_subsequence(&[4001, 4009], &STREAM2_ORDER));
    assert!(!is_subsequence(&[4000, 4000], &STREAM2_ORDER));
    assert!(!is_subsequence(&[4002], &STREAM2_ORDER));
}

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn every_game_dat_stream2_container_is_a_subsequence_of_the_order() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return;
    };
    let mut archive = match LegacyArchive::open_path(&path) {
        Ok(archive) => archive,
        Err(error) => {
            announce_skip(&format!("{}: {error}", path.display()));
            return;
        }
    };
    let mut slots = BTreeSet::new();
    let ids: Vec<u32> = archive
        .directory_records()
        .filter(|r| slots.insert(r.mft_index))
        .map(|r| r.file_id)
        .collect();
    let mut containers = 0_usize;
    let mut out_of_order = Vec::new();
    for file_id in ids {
        let Ok(plain) = archive.read_plain_stream(file_id, 2) else {
            continue;
        };
        let Ok(chunks) = MapChunks::parse(&plain) else {
            continue;
        };
        let listed: Vec<u32> = chunks.iter().map(|c| c.id.raw()).collect();
        containers += 1;
        if !is_subsequence(&listed, &STREAM2_ORDER) {
            out_of_order.push((file_id, listed));
        }
    }
    println!(
        "{containers} stream-2 containers, {} out of order",
        out_of_order.len()
    );
    assert!(
        containers > 0,
        "no stream-2 container in {}",
        path.display()
    );
    let first: Vec<_> = out_of_order.iter().take(20).collect();
    assert!(
        out_of_order.is_empty(),
        "stream-2 containers out of order: {first:?}"
    );
}
