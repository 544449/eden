//! Real map chunks out of the retail archive.
//!
//! Real FFNA map payloads, decompressed with `eden-compress`: the part of
//! checking the `eden-assets` map-chunk parser that can live here.
//!
//! # Why the parser is not called from this file
//!
//! `eden-assets` has exactly three edges — `eden-core`,
//! `eden-math`, `eden-compat` — and `eden-container` is not among them, in either
//! direction. So extraction cannot live in `eden-assets`, and the parser
//! cannot be called from `eden-container`. This test therefore does everything
//! *up to* the parser:
//!
//! - reads real streams out of the retail archive through the legacy reader,
//! - decompresses them with `eden-compress`,
//! - identifies which are FFNA containers, by the 5-byte header and nothing
//!   more — **it deliberately does not walk chunk records**, because
//!   reimplementing `MapChunks::parse` here to check `MapChunks::parse` would
//!   be a test of a copy rather than of the parser,
//! - and writes them into a real Eden container and reads them back, an
//!   end-to-end retail-to-Eden path. The container is a temp one, deleted on
//!   exit.
//!
//! # Running it
//!
//! ```text
//! cargo test -p eden-container --test all -- real_map_extraction:: --ignored --nocapture
//! ```
//!
//! `#[ignore]`d because it needs the 4.2 GB retail archive, which is not in
//! the repo and not on CI. The **skip path is not ignored** and does run
//! everywhere — the project's gated-test shape: the branch that executes on every machine
//! but the reference machine is the one most likely to rot unnoticed.

use crate::common;

use common::{TempDir, announce_skip};
use eden_container::container::{Container, ContainerOptions};
use eden_container::legacy::{Compression, LegacyArchive};
use eden_core::{AssetId, SourceKey};
use std::collections::BTreeMap;
use std::fs::File;

/// The FFNA container magic (`eden_assets::map::container::MAGIC`).
///
/// Four bytes, restated rather than imported: `eden-container` has no edge to
/// `eden-assets` and must not acquire one for a test constant.
const FFNA_MAGIC: &[u8; 4] = b"ffna";

/// How many live file ids to sample. The archive holds ~171k; a few thousand
/// is enough to census the container types and keep the run under a minute.
const SAMPLE: usize = 4000;

/// Largest payload this test will decompress, matching the container's own
/// ceiling. A retail entry above it is counted and skipped rather than
/// allowed to size an allocation.
const MAX_PLAIN: u64 = 0x3f0_0000;

#[derive(Default, Debug)]
struct Census {
    sampled: usize,
    stored: usize,
    compressed: usize,
    decompress_failed: usize,
    too_large: usize,
    read_failed: usize,
    ffna: usize,
    /// FFNA container-type byte -> how many carried it.
    ffna_types: BTreeMap<u8, usize>,
    plain_bytes: u64,
    /// Bytes the retail archive spent on the payloads that were kept, in
    /// **the game's** codec.
    ///
    /// Transcoding to LZ4 may cost disk. This is the numerator of that
    /// measurement; the container's own `stored_bytes` is the other half.
    retail_stored_bytes: u64,
}

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
// One long function on purpose: it is a linear script — open, sample,
// decompress, write, reopen, verify, report — and splitting it would thread
// six values through four helpers to satisfy a line count, making the one
// thing a reader wants (the order of the steps) harder to see.
#[allow(clippy::too_many_lines)]
fn real_ffna_payloads_decompress_and_survive_a_container_round_trip() {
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
    let mut archive = LegacyArchive::open(file).expect("parse Gw.dat header/mft/directory");

    // **Not `SourceKey::archive_stream1`**: a chain head's stream index is mostly
    // `0`, sometimes `2`, rarely `1`, so each record's own head stream is used.
    let ids: Vec<(u32, u16)> = archive
        .directory_records()
        .filter_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| (r.file_id, u16::from(e.stream_index)))
        })
        .take(SAMPLE)
        .collect();

    let container_dir = TempDir::new("retail-ingest");
    Container::create(
        container_dir.path(),
        ContainerOptions {
            segment_bytes_log2: 28, // 256 MiB: this is a sample, not a full ingest
            session: 0x00C0_FFEE,
        },
    )
    .expect("create container");
    let container = Container::open(container_dir.path()).expect("open container");

    let mut census = Census::default();
    let mut written: Vec<(AssetId, Vec<u8>)> = Vec::new();

    {
        let mut writer = container.open_writer().expect("writer");
        for (file_id, stream) in ids {
            census.sampled = census.sampled.saturating_add(1);
            let Ok(raw) = archive.read_raw(SourceKey::Archive { file_id, stream }) else {
                // Counted rather than failed: the census stays honest about
                // what it did not look at.
                census.read_failed = census.read_failed.saturating_add(1);
                continue;
            };

            let retail_bytes = u64::try_from(raw.bytes.len()).expect("64-bit");
            let Some(plain) = plaintext(raw, &mut census) else {
                continue;
            };

            census.plain_bytes = census
                .plain_bytes
                .saturating_add(u64::try_from(plain.len()).expect("64-bit"));

            let Some(container_type) = ffna_type(&plain) else {
                continue;
            };
            census.ffna = census.ffna.saturating_add(1);
            *census.ffna_types.entry(container_type).or_insert(0) += 1;
            census.retail_stored_bytes = census.retail_stored_bytes.saturating_add(retail_bytes);

            let id = AssetId::from_raw(u64::from(file_id));
            writer.put(id, &plain).expect("put");
            written.push((id, plain));
        }
        writer.close().expect("close");
    }

    print_census(&census);

    // The measurement that matters most, and the one that would have been
    // invisible without real data: how often the real archive's own framing
    // does not decode.
    assert_eq!(
        census.decompress_failed, 0,
        "every compressed head-stream payload in the sample must decode; \
         {} did not, which is a finding about eden-compress or about the \
         trailing-u32 length rule, not about this test",
        census.decompress_failed
    );
    assert!(
        census.ffna > 0,
        "the first {SAMPLE} live file ids contained no FFNA container at all, \
         which means the sample is in the wrong region of the archive rather \
         than that FFNA is absent"
    );

    // And the end-to-end claim: real retail bytes, decompressed, transcoded to
    // LZ4, committed, and read back byte-exact through a reopen.
    drop(container);
    let reopened = Container::open(container_dir.path()).expect("reopen");
    for (id, want) in &written {
        assert_eq!(
            &reopened.read(*id).expect("read back"),
            want,
            "asset {id} did not survive the round trip"
        );
    }
    let report = reopened.verify().expect("verify");
    println!(
        "container: {} records, {} stored bytes from {} plain bytes ({:.1}% of plain)",
        report.records,
        report.stored_bytes,
        report.plain_bytes,
        ratio(report.stored_bytes, report.plain_bytes)
    );

    // The codec choice's cost over the sample: the game's Huffman-plus-LZ codec
    // likely compresses better than LZ4 block. If the expansion is large, the answer
    // is a higher-compression setting or a different codec Eden chooses, under the
    // same closed set, not a retail variant.
    println!(
        "codec cost: retail {} bytes -> LZ4 {} bytes ({:.1}% of retail, {:+.1}% change)",
        census.retail_stored_bytes,
        report.stored_bytes,
        ratio(report.stored_bytes, census.retail_stored_bytes),
        ratio(report.stored_bytes, census.retail_stored_bytes) - 100.0
    );
}

/// One archive stream's decompressed bytes, or `None` with the census
/// updated to say why not.
///
/// This is `eden-container::legacy` and `eden-compress` composed, which is the
/// pairing the crate split permits: the legacy reader may name the decoder
/// because the *format imposes* it, while LZ4 — the codec Eden **chose** —
/// stays on the other side.
#[allow(clippy::expect_used)] // a helper, not a `#[test]` body
fn plaintext(raw: eden_container::legacy::RawStream, census: &mut Census) -> Option<Vec<u8>> {
    match raw.compression {
        Compression::Stored => {
            census.stored = census.stored.saturating_add(1);
            Some(raw.bytes)
        }
        Compression::Compressed => {
            census.compressed = census.compressed.saturating_add(1);
            // The uncompressed length is in the extent's trailer record, which
            // is not compressed data. On the wire the same parameter
            // comes from the *service* and is attacker-controlled -- which is
            // why it is bounded here before it sizes anything, exactly as
            // the read path requires there.
            let Some((body, len)) = eden_container::legacy::split_plain_size_trailer(&raw.bytes)
            else {
                census.decompress_failed = census.decompress_failed.saturating_add(1);
                return None;
            };
            if u64::from(len) >= MAX_PLAIN {
                census.too_large = census.too_large.saturating_add(1);
                return None;
            }
            let mut out = vec![0u8; usize::try_from(len).expect("64-bit")];
            let Ok(()) = eden_compress::decompress_into(body, &mut out, None) else {
                census.decompress_failed = census.decompress_failed.saturating_add(1);
                return None;
            };
            Some(out)
        }
    }
}

fn print_census(census: &Census) {
    println!("--- retail Gw.dat -> eden container, {SAMPLE} sampled ---");
    println!("head-stream reads that failed: {}", census.read_failed);
    println!("stored entries:                {}", census.stored);
    println!("compressed entries:            {}", census.compressed);
    println!(
        "decompression failures:        {}",
        census.decompress_failed
    );
    println!("over the {MAX_PLAIN:#x} ceiling:   {}", census.too_large);
    println!("decompressed bytes:            {}", census.plain_bytes);
    println!("FFNA containers found:         {}", census.ffna);
    for (kind, count) in &census.ffna_types {
        println!("  container type {kind:#04x}: {count}");
    }
}

/// The FFNA container type byte, if `bytes` is an FFNA container.
///
/// Five bytes and no further: `eden-assets` owns the chunk walk, and
/// reimplementing it here to check it would be testing a copy.
fn ffna_type(bytes: &[u8]) -> Option<u8> {
    let (magic, rest) = bytes.split_at_checked(4)?;
    if magic != FFNA_MAGIC {
        return None;
    }
    rest.first().copied()
}

/// `stored / plain` as a percentage, saturating and division-safe.
fn ratio(stored: u64, plain: u64) -> f64 {
    if plain == 0 {
        return 0.0;
    }
    #[allow(clippy::cast_precision_loss)] // a percentage for a printed line
    let (s, p) = (stored as f64, plain as f64);
    s / p * 100.0
}
