//! The texture writer against retail bytes: for every ATEX in a retail archive,
//!
//! 1. **writer**: its own levels, decoded and packed again by
//!    `texture::atex_write::encode_atex`, against the stored file;
//! 2. **bloat**: its level 0 alone, packed as the service serves it and run
//!    through `texture::bloat::bloat_atex_as` under both roundings, against
//!    the stored file.
//!
//! Prints counts and file ids only; no byte of the publisher content.
//!
//! ```text
//! cargo test -p eden-assets --test all -- real_texture_bloat:: --ignored --nocapture
//! ```
//!
//! `EDEN_GAME_DAT` names the archive; `EDEN_REQUIRE_GAME_DAT=1` turns a skip
//! into a failure; `EDEN_TEX_FROM` / `EDEN_TEX_TO` bound the directory slots
//! swept (a run in parts), `EDEN_TEX_ONLY=<file id>` one file.
//!
//! # Why this file may name `eden-container`
//!
//! A `[dev-dependency]` of `eden-assets`, exempt from the edge table by
//! design (the crate-boundary check).

#![allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    reason = "a census over one archive: counters and offsets of files it read"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;

use eden_assets::map::bloat::IntensityRounding;
use eden_assets::texture::atex_write::encode_atex;
use eden_assets::texture::bloat::bloat_atex_as;
use eden_assets::texture::{AtexImage, DEFAULT_DIMENSION_CAP};
use eden_container::legacy::LegacyArchive;

use crate::common::REQUIRE_ENV;

const EXAMPLES: usize = 8;
/// The class of a bloat miss whose size is not a power of two.
const ODD_SIZE: &str = "not a power of two";

#[derive(Default)]
struct Row {
    files: usize,
    writer: usize,
    /// Bloats equal to the stored file: under half away only, half even
    /// only, or both.
    away: usize,
    even: usize,
    either: usize,
    /// Writer misses by the first differing level and whether its `flags`
    /// already differ.
    writer_miss: BTreeMap<String, usize>,
    writer_examples: Vec<u32>,
    /// Bloat misses, classed as the writer's.
    bloat_miss: BTreeMap<String, usize>,
    bloat_examples: Vec<u32>,
}

/// The level records of an ATEX file: `(flags, record bytes)`.
fn records(file: &[u8]) -> Vec<(u32, &[u8])> {
    let mut out = Vec::new();
    let mut at = 12;
    while at + 8 <= file.len() {
        let len = u32::from_le_bytes(file[at..at + 4].try_into().unwrap_or_default()) as usize;
        let flags = u32::from_le_bytes(file[at + 4..at + 8].try_into().unwrap_or_default());
        let end = (at + len.max(8)).min(file.len());
        out.push((flags, &file[at..end]));
        at = end;
    }
    out
}

fn writer_miss(ours: &[u8], theirs: &[u8]) -> String {
    if ours.get(..12) != theirs.get(..12) {
        return "header".to_owned();
    }
    let (a, b) = (records(ours), records(theirs));
    for (n, (x, y)) in a.iter().zip(&b).enumerate() {
        if x != y {
            let what = if x.0 == y.0 {
                "same flags"
            } else {
                "flags differ"
            };
            return format!("level {n}, {what}");
        }
    }
    if a.len() == b.len() {
        format!("trailing bytes {} vs {}", ours.len(), theirs.len())
    } else {
        format!("levels {} vs {}", a.len(), b.len())
    }
}

#[test]
#[ignore = "needs a retail Gw.dat"]
#[allow(
    clippy::too_many_lines,
    reason = "one retail census: the per-file loop and its per-class tallies read as one report"
)]
fn texture_bloat_matches_stored_files() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        let required = std::env::var_os(REQUIRE_ENV).is_some_and(|v| v == "1");
        assert!(!required, "{REQUIRE_ENV}=1 but EDEN_GAME_DAT is not set");
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT not set");
        return;
    };
    let archive = File::open(&path)
        .ok()
        .and_then(|file| LegacyArchive::open(file).ok());
    let Some(mut archive) = archive else {
        let required = std::env::var_os(REQUIRE_ENV).is_some_and(|v| v == "1");
        assert!(
            !required,
            "{REQUIRE_ENV}=1 but {} is unusable",
            path.display()
        );
        println!("SKIPPED -- NOT A PASS: {} is unusable", path.display());
        return;
    };
    let env = |name: &str| {
        std::env::var(name)
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
    };
    let (from, to) = (
        env("EDEN_TEX_FROM").unwrap_or(0),
        env("EDEN_TEX_TO").unwrap_or(usize::MAX),
    );
    let only = env("EDEN_TEX_ONLY");
    let mut seen = BTreeSet::new();
    let ids: Vec<u32> = archive
        .directory_records()
        .filter(|r| seen.insert(r.mft_index))
        .map(|r| r.file_id)
        .enumerate()
        .filter(|&(i, _)| from <= i && i < to)
        .map(|(_, id)| id)
        .filter(|&id| only.is_none_or(|o| o == id as usize))
        .collect();
    let mut rows: BTreeMap<String, Row> = BTreeMap::new();
    let mut unreadable = 0;
    for file_id in ids {
        let Ok(stored) = archive.read_plain(file_id) else {
            continue;
        };
        if !stored.starts_with(b"ATEX") {
            continue;
        }
        let Ok(image) = AtexImage::parse(&stored, DEFAULT_DIMENSION_CAP) else {
            unreadable += 1;
            continue;
        };
        let desc = image.desc();
        if only.is_some() {
            println!(
                "file {file_id}: {:?} {}x{}, {} level records parsed",
                desc.format, desc.width, desc.height, desc.levels
            );
        }
        let mut levels = Vec::new();
        for level in 0..desc.levels {
            let mut dst = vec![0u8; usize::try_from(desc.level_bytes(level)).unwrap_or(0)];
            if image.decode_level_into(level, &mut dst).is_err() {
                break;
            }
            levels.push(dst);
        }
        if levels.len() != usize::from(desc.levels) {
            unreadable += 1;
            continue;
        }
        let row = rows.entry(format!("{:?}", desc.format)).or_default();
        row.files += 1;
        let refs: Vec<&[u8]> = levels.iter().map(Vec::as_slice).collect();
        let served = encode_atex(desc.format, desc.width, desc.height, &refs[..1]);
        let away = bloat_atex_as(&served, IntensityRounding::HalfAway);
        let even = bloat_atex_as(&served, IntensityRounding::HalfEven);
        let is_stored = |b: &Result<Vec<u8>, _>| b.as_ref().is_ok_and(|b| *b == stored);
        let packed = encode_atex(desc.format, desc.width, desc.height, &refs);
        if packed == stored {
            row.writer += 1;
        } else {
            // The stored file's blocks, once decoded, need not pack the same way again.
            let class = if is_stored(&away) || is_stored(&even) {
                "its bloat is the stored file".to_owned()
            } else {
                writer_miss(&packed, &stored)
            };
            *row.writer_miss.entry(class).or_default() += 1;
            if row.writer_examples.len() < EXAMPLES {
                row.writer_examples.push(file_id);
            }
        }
        match (is_stored(&away), is_stored(&even)) {
            (true, true) => row.either += 1,
            (true, false) => row.away += 1,
            (false, true) => row.even += 1,
            (false, false) => {
                let class =
                    away.map_or_else(|e| format!("refused: {e}"), |b| writer_miss(&b, &stored));
                let class = if desc.width.is_power_of_two() && desc.height.is_power_of_two() {
                    class
                } else {
                    format!("{ODD_SIZE}, {class}")
                };
                *row.bloat_miss.entry(class).or_default() += 1;
                if row.bloat_examples.len() < EXAMPLES {
                    row.bloat_examples.push(file_id);
                }
            }
        }
    }
    println!(
        "\n=== texture bloat vs stored files ({}) ===",
        path.display()
    );
    println!("unreadable {unreadable}");
    let (mut files, mut writer, mut bloat) = (0, 0, [0; 3]);
    for (format, r) in &rows {
        files += r.files;
        writer += r.writer;
        for (sum, n) in bloat.iter_mut().zip([r.away, r.even, r.either]) {
            *sum += n;
        }
        println!(
            "{format:<5} files {:>6} writer identical {:>6} bloat identical: half away only {:>6} \
             half even only {:>6} either {:>6} writer misses {:?} e.g. {:?} bloat misses {:?} \
             e.g. {:?}",
            r.files,
            r.writer,
            r.away,
            r.even,
            r.either,
            r.writer_miss,
            r.writer_examples,
            r.bloat_miss,
            r.bloat_examples
        );
    }
    let [away, even, either] = bloat;
    println!(
        "TOTAL files {files} writer identical {writer} bloat identical: half away only {away} \
         half even only {even} either {either}"
    );
    assert!(files > 0, "control failed: no ATEX read");
    // The known writer misses: a stored file holding a level record past the parser's count
    // (`AtexImage` stops when both axes are exhausted), and one whose bloat is the stored
    // file. Any other difference is a regression.
    let other: Vec<&String> = rows
        .values()
        .flat_map(|r| r.writer_miss.keys())
        .filter(|class| !class.starts_with("levels ") && !class.starts_with("its bloat"))
        .collect();
    assert!(
        other.is_empty(),
        "writer misses outside the known classes: {other:?}"
    );
    // Every file is one of the two roundings', but for some odd sizes.
    // How those were scaled is not known.
    let other: Vec<&String> = rows
        .values()
        .flat_map(|r| r.bloat_miss.keys())
        .filter(|class| !class.starts_with(ODD_SIZE))
        .collect();
    assert!(
        other.is_empty(),
        "bloat misses outside the known class: {other:?}"
    );
}
