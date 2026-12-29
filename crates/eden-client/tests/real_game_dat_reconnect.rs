//! Eden's reconnect record written into file 11
//! of a **copy** of the retail archive (`GameDatRecord`, through
//! `eden_container::legacy::write`) and read back as a start-up reads its
//! reconnect data: a fresh archive open (header, MFT and directory checks; the
//! directory's id lookup), the size (it must be `0x49`), then version,
//! `BuildId`, CRC-32 over `0x45` bytes and the age (`ReconnectData::decode`).
//! Then deleted, and the archive reopened again.
//!
//! ```text
//! EDEN_GAME_DAT_COPY=<a copy of the archive> cargo test -p eden-client --test all -- real_game_dat_reconnect:: --ignored --nocapture
//! ```
//!
//! It refuses a path named `EDEN_GAME_DAT` or the default install path (never
//! the original archive).

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::arithmetic_side_effects,
    reason = "a retail-gated test: a panic names the broken fixture"
)]

use std::io::{Read, Seek, SeekFrom};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

use eden_account::msg::atoc::RedirectClientResponse;
use eden_account::msg::{Guid, NetAddress};
use eden_client::session::reconnect_data::{
    GAME_DAT_FILE_ID, GameDatRecord, LocalRecord, RECORD_LEN, ReconnectData, minutes_since_2001_now,
};
use eden_container::legacy::LegacyArchive;

/// Set to `1` to turn a skipped run into a failure.
const REQUIRE_ENV: &str = "EDEN_REQUIRE_GAME_DAT";
/// The copy's variable.
const COPY_ENV: &str = "EDEN_GAME_DAT_COPY";
/// Any build id: the record is checked against the one it was written for.
const BUILD: u32 = 39_167;

fn record(written: u32) -> ReconnectData {
    ReconnectData {
        redirect: RedirectClientResponse {
            trans: 0,
            map_token: 0x1122_3344,
            map_id: 449,
            address: NetAddress {
                family: NetAddress::AF_INET,
                port: 9112,
                addr: Ipv4Addr::new(192, 0, 2, 7),
            },
            player_token: 0x5566_7788,
        },
        mission_map: 3,
        unknown1: 0,
        character: Guid::new([0xab; Guid::LEN]),
        written,
    }
}

/// The header's `flags` word (`+0x1C`; bit 0 modification in progress).
fn header_flags(path: &Path) -> u32 {
    let mut f = std::fs::File::open(path).expect("open copy");
    f.seek(SeekFrom::Start(0x1c)).expect("seek");
    let mut w = [0_u8; 4];
    f.read_exact(&mut w).expect("read flags");
    u32::from_le_bytes(w)
}

/// A fresh open, as a start-up does; panics on any refusal.
fn open(path: &Path) -> LegacyArchive<std::fs::File> {
    LegacyArchive::open_path(path).expect("the archive opens: header, MFT and directory checks")
}

/// Sample file ids (spread over the directory) and their plain bytes.
fn sample(path: &Path) -> Vec<(u32, Vec<u8>)> {
    let mut a = open(path);
    let ids: Vec<u32> = a
        .directory_records()
        .map(|r| r.file_id)
        .filter(|&id| id != GAME_DAT_FILE_ID)
        .collect();
    let step = ids.len().checked_div(8).unwrap_or(0).max(1);
    ids.iter()
        .step_by(step)
        .take(8)
        .map(|&id| (id, a.read_plain(id).expect("sample file reads")))
        .collect()
}

fn same_files(path: &Path, before: &[(u32, Vec<u8>)]) {
    let mut a = open(path);
    for (id, bytes) in before {
        assert_eq!(
            &a.read_plain(*id).expect("sample rereads"),
            bytes,
            "file {id}"
        );
    }
}

#[test]
#[ignore = "requires a COPY of the retail Gw.dat (EDEN_GAME_DAT_COPY); never the original"]
fn the_reconnect_record_round_trips_through_a_game_dat_copy() {
    let Some(path) = std::env::var_os(COPY_ENV).map(PathBuf::from) else {
        skip(&format!("{COPY_ENV} not set"));
        return;
    };
    if !path.exists() {
        skip(&format!("{} not present", path.display()));
        return;
    }
    let canon = |p: &Path| std::fs::canonicalize(p).ok();
    if let Some(original) = eden_core::retail::game_dat_path() {
        assert!(
            canon(&original).is_none() || canon(&original) != canon(&path),
            "{} is the original archive: refusing to write",
            path.display()
        );
    }

    let before = open(&path).stats();
    let had = open(&path).find_mft_index(GAME_DAT_FILE_ID).is_some();
    // The game's own small files: their ids, sizes and compression.
    {
        let a = open(&path);
        for id in 1..=32 {
            if let Some(e) = a.find_mft_index(id).and_then(|i| a.entry(i)) {
                println!(
                    "file {id}: size {} compression {} flags {:#x}",
                    e.size, e.compression, e.flags
                );
            }
        }
    }
    let files = sample(&path);
    let store = GameDatRecord::new(path.clone(), GAME_DAT_FILE_ID);

    for pass in 0..2 {
        let now = minutes_since_2001_now();
        let data = record(now - pass);
        store.write(&data.encode(BUILD)).expect("write file 11");
        assert_eq!(header_flags(&path) & 1, 0, "the flush completed");
        let mut a = open(&path);
        let index = a
            .find_mft_index(GAME_DAT_FILE_ID)
            .expect("file 11 in the directory");
        let entry = *a.entry(index).expect("its MFT entry");
        assert_eq!(
            (
                entry.size,
                entry.compression,
                entry.is_used(),
                entry.is_first_stream()
            ),
            (u32::try_from(RECORD_LEN).expect("len"), 0, true, true),
            "pass {pass}"
        );
        let bytes = a.read_plain(GAME_DAT_FILE_ID).expect("the record reads");
        assert_eq!(bytes.len(), RECORD_LEN, "the client wants 0x49 bytes");
        assert_eq!(
            ReconnectData::decode(&bytes, BUILD, now),
            Ok(data),
            "the record passes the read checks"
        );
        assert_eq!(store.read().as_deref(), Some(&bytes[..]));
        let stats = a.stats();
        assert_eq!(
            stats.directory_live_records,
            before.directory_live_records + u64::from(!had),
            "one record more (none if file 11 was there)"
        );
        same_files(&path, &files);
    }

    store.delete().expect("delete file 11");
    assert_eq!(header_flags(&path) & 1, 0, "the flush completed");
    let a = open(&path);
    assert_eq!(
        a.find_mft_index(GAME_DAT_FILE_ID),
        None,
        "gone from the directory"
    );
    assert_eq!(store.read(), None);
    assert_eq!(
        a.stats().directory_live_records,
        before.directory_live_records - u64::from(had)
    );
    same_files(&path, &files);
    println!(
        "file 11 before: {had}; directory records {} -> {}",
        before.directory_live_records,
        a.stats().directory_live_records
    );
}

fn skip(why: &str) {
    assert!(
        std::env::var_os(REQUIRE_ENV).is_none_or(|v| v != "1"),
        "{REQUIRE_ENV}=1 but {why}"
    );
    println!("SKIPPED -- NOT A PASS: {why}");
}
