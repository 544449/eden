//! [`LegacyArchiveSource`] against the game's own archive.
//!
//! A file can have several streams. The network file service answers with MFT
//! stream 0, but a model's geometry chunk `0x0FA0` is in the directory record's
//! head stream (stream 2 for file 386733). `LegacyArchiveSource` must serve the
//! head stream; see `eden_store::legacy_source`. Serving stream 0 would return a
//! well-formed FFNA container of the wrong size with no geometry, which the
//! length assertions catch.
//!
//! `#[ignore]`d: it needs the game's own archive (`EDEN_GAME_DAT`).

use eden_store::asset::{FetchRequest, Presence, Provenance, Verification};
use eden_store::pool::block_on;
use eden_store::{AssetSource, LegacyArchiveSource};

use eden_core::AssetId;
use std::path::Path;

/// Chapter 1's backdrop, and the plaintext length of its head stream. Its
/// stream 0 is 920,061 bytes.
const BACKDROP: u32 = 386_733;
const BACKDROP_HEAD_BYTES: usize = 1_629_001;
const BACKDROP_STREAM_ZERO_BYTES: usize = 920_061;

/// Chapter 1's slow sky: head 4,496, stream 0 3,343.
const SKY: u32 = 386_743;
const SKY_HEAD_BYTES: usize = 4_496;

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn the_source_serves_the_head_stream_and_not_what_the_file_service_returns() {
    let Some(source) = open() else {
        return;
    };

    for (file_id, expected) in [(BACKDROP, BACKDROP_HEAD_BYTES), (SKY, SKY_HEAD_BYTES)] {
        let id = AssetId::from_raw(u64::from(file_id));
        assert_eq!(
            source.probe(id),
            Presence::Present,
            "{file_id} should probe"
        );

        let asset = block_on(source.fetch(FetchRequest::one_off(id)))
            .unwrap_or_else(|e| panic!("{file_id}: {e}"));

        assert_eq!(
            asset.bytes.len(),
            expected,
            "{file_id} must be the HEAD stream. {BACKDROP_STREAM_ZERO_BYTES} would mean stream 0 \
             -- what the file service returns, and what has no geometry chunk"
        );
        assert_eq!(asset.id, id);
        // Stream 0 is an FFNA container too, so the length above tells the
        // streams apart and this is only a sanity check.
        assert_eq!(
            asset.bytes.get(..4),
            Some(&b"ffna"[..]),
            "{file_id} should be an FFNA container"
        );
        // The archive's own CRC-32, which neither Eden nor a network peer
        // supplied -- the same standing as a container read.
        assert_eq!(asset.verification, Verification::Independent);
        assert!(matches!(asset.provenance, Provenance::LegacyArchive));
    }
}

/// Fails on a source that reports `Present` for an id the directory does not
/// name, which would stop a composing chain from falling through to one that
/// does hold it.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn an_id_the_directory_does_not_name_is_absent_and_falls_through() {
    let Some(source) = open() else {
        return;
    };

    for id in [
        AssetId::from_raw(0),
        AssetId::from_raw(u64::from(u32::MAX) + 1),
    ] {
        assert_eq!(source.probe(id), Presence::Absent, "{id} should be absent");
        let error = block_on(source.fetch(FetchRequest::one_off(id)))
            .expect_err("an id the directory does not name must not resolve");
        assert!(
            error.should_fall_through(),
            "{id}: absence must fall through so a chain can try another source, got {error}"
        );
    }
}

/// Opens the archive, or prints why it was skipped and returns `None`.
///
/// Two reasons to skip: the archive is missing, or locked (the running game
/// opens it with a share mode that excludes readers, Windows error 32). Point
/// `EDEN_GAME_DAT` at a copy of the install rather than closing the game.
fn open() -> Option<LegacyArchiveSource> {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return None;
    };
    if !Path::new(&path).exists() {
        announce_skip(&format!(
            "{} not present -- set EDEN_GAME_DAT to an archive on this machine",
            path.display()
        ));
        return None;
    }
    match LegacyArchiveSource::open(&path) {
        Ok(source) => {
            assert!(!source.is_empty(), "a retail archive names file ids");
            Some(source)
        }
        Err(error) => {
            announce_skip(&format!(
                "{} would not open ({error}) -- if the game is running, point \
                 EDEN_GAME_DAT at a copy",
                path.display()
            ));
            None
        }
    }
}

/// Set to `1` to turn a skipped retail run into a failure.
///
/// Without it a machine that cannot reach the archive prints, returns, and
/// the run reports `ok` having examined nothing. Same variable, same wording
/// and same shape as `eden-assets/tests/real_environment_chunk.rs`.
const REQUIRE_ENV: &str = "EDEN_REQUIRE_GAME_DAT";

/// Announces a skip, or turns it into a failure under [`REQUIRE_ENV`]. The
/// wording is deliberate: a bare `skipping:` reads as a pass in a scrolling log.
///
/// # Panics
///
/// If `EDEN_REQUIRE_GAME_DAT=1` and the archive was not reachable.
fn announce_skip(reason: &str) {
    let required = std::env::var_os(REQUIRE_ENV).is_some_and(|value| value == "1");
    assert!(
        !required,
        "{REQUIRE_ENV}=1 but the archive is unusable: {reason}"
    );
    println!("SKIPPED -- NOT A PASS: {reason}");
}
