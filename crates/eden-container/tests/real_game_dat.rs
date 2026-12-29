//! Integration test against the real archive.
//!
//! `#[ignore]`d: the file is 4.2 GB, lives outside the repo
//! (the installed archive, named by `EDEN_GAME_DAT`), and `.gitignore` already excludes
//! payloads, so a developer without the game must still be able to run
//! `cargo test -p eden-container` and get a clean pass. This test opens the
//! real archive and prints the measurements Eden's own container is designed
//! against.
//!
//! Run explicitly with `cargo test -p eden-container --test all -- real_game_dat:: --ignored --nocapture`.

use crate::common::announce_skip;
use eden_container::legacy::LegacyArchive;
use std::fs::File;

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn measure_the_real_archive() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return;
    };
    if !path.exists() {
        announce_skip(&format!(
            "{} not present -- set EDEN_GAME_DAT to an archive on this machine",
            path.display()
        ));
        return;
    }

    let file = File::open(&path).expect("open Gw.dat");
    let archive = LegacyArchive::open(file).expect("parse Gw.dat header/mft/directory");

    let stats = archive.stats();
    println!("--- Gw.dat measurements ---");
    println!("mft entryCount (incl. slot 0): {}", stats.mft_entry_count);
    println!("used entries:                  {}", stats.used_entries);
    println!("free entries:                  {}", stats.free_entries);
    println!(
        "compressed (method 8) entries: {}",
        stats.compressed_entries
    );
    println!("stored (method 0) entries:     {}", stats.stored_entries);
    println!(
        "other-compression entries:     {}",
        stats.other_compression_entries
    );
    println!(
        "directory live records:        {}",
        stats.directory_live_records
    );
    println!(
        "on-disk size: min {} median {} p90 {} max {} total {}",
        stats.min_size, stats.median_size, stats.p90_size, stats.max_size, stats.total_size
    );

    // Sanity bounds, not exact-value assertions: the file may be repatched
    // between measurements.
    assert!(
        stats.mft_entry_count > 100_000,
        "sanity: archive looks too small"
    );
    assert!(stats.used_entries <= u64::from(stats.mft_entry_count));
    assert!(stats.free_entries <= u64::from(stats.mft_entry_count));
    assert_eq!(
        stats.used_entries + stats.free_entries,
        u64::from(stats.mft_entry_count) - 1, // slot 0 is the header record, not counted
        "every non-header slot is either used or free"
    );
    assert!(stats.directory_live_records > 0);
    assert!(stats.max_size >= stats.min_size);

    // Reserved system entries must resolve.
    assert!(archive.entry(1).is_some(), "slot 1: the header itself");
    assert!(archive.entry(2).is_some(), "slot 2: the directory");
    assert!(archive.entry(3).is_some(), "slot 3: the MFT itself");
}
