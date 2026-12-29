//! The terrain-tile bloat against retail bytes: for every `ATTX` in a retail
//! archive, its level 0 alone, packed as `ATTX`, through
//! `texture::attx_bloat::bloat_attx` and under the older rounding, against the
//! stored file. With `EDEN_SERVED_CONTAINER` (a live `-image` container, read
//! only) the files it holds as served are bloated too and compared with the
//! archive's.
//!
//! Prints counts and file ids only; no byte of the publisher content.
//!
//! ```text
//! cargo test -p eden-assets --test all -- real_attx_bloat:: --ignored --nocapture
//! ```
//!
//! `EDEN_GAME_DAT` names the archive; `EDEN_REQUIRE_GAME_DAT=1` turns a skip
//! into a failure; `EDEN_TEX_ONLY=<file id>` one file.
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
use eden_assets::texture::atex_write::encode_attx;
use eden_assets::texture::attx_bloat::{bloat_attx, bloat_attx_as};
use eden_assets::texture::{AtexImage, DEFAULT_DIMENSION_CAP};
use eden_container::legacy::LegacyArchive;

use crate::common::REQUIRE_ENV;

const EXAMPLES: usize = 8;

/// Which part of the file first differs: the `ATTX` image, the `ffna`
/// container, or the trailer (by the stored trailer's `attxBytes`).
fn miss(ours: &[u8], theirs: &[u8]) -> String {
    let split = |f: &[u8]| {
        f.len()
            .checked_sub(12)
            .and_then(|t| f.get(t..t + 4))
            .and_then(|b| b.try_into().ok())
            .map_or(0, |b| usize::try_from(u32::from_le_bytes(b)).unwrap_or(0))
    };
    let (a, b) = (split(ours), split(theirs));
    if a != b || ours.get(..a) != theirs.get(..b) {
        return format!("attx image ({a} vs {b} bytes)");
    }
    let first = ours.iter().zip(theirs).position(|(x, y)| x != y);
    match first {
        Some(at) if at + 12 >= ours.len().min(theirs.len()) => "trailer".to_owned(),
        Some(at) => format!("ffna at +{}", at - a),
        None => format!("length {} vs {}", ours.len(), theirs.len()),
    }
}

#[derive(Default)]
struct Tally {
    files: usize,
    identical: usize,
    misses: BTreeMap<String, usize>,
    examples: Vec<u32>,
}

impl Tally {
    fn add(&mut self, id: u32, ours: Option<Vec<u8>>, stored: &[u8]) {
        self.files += 1;
        match ours {
            Some(o) if o == stored => self.identical += 1,
            other => {
                let class =
                    other.map_or_else(|| "stored as served".to_owned(), |o| miss(&o, stored));
                *self.misses.entry(class).or_default() += 1;
                if self.examples.len() < EXAMPLES {
                    self.examples.push(id);
                }
            }
        }
    }

    fn print(&self, what: &str) {
        println!(
            "{what}: files {} identical {} misses {:?} e.g. {:?}",
            self.files, self.identical, self.misses, self.examples
        );
    }
}

#[test]
#[ignore = "needs a retail Gw.dat"]
fn attx_bloat_matches_stored_files() {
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
    let served = std::env::var_os("EDEN_SERVED_CONTAINER").map(|p| {
        eden_container::Container::open(std::path::Path::new(&p)).expect("the served container")
    });
    let only = std::env::var("EDEN_TEX_ONLY")
        .ok()
        .and_then(|v| v.parse::<u32>().ok());
    let mut seen = BTreeSet::new();
    let ids: Vec<u32> = archive
        .directory_records()
        .filter(|r| seen.insert(r.mft_index))
        .map(|r| r.file_id)
        .filter(|&id| only.is_none_or(|o| o == id))
        .collect();
    let (mut from_level0, mut from_served) = (Tally::default(), Tally::default());
    let (mut half_even, mut neither) = (Tally::default(), Vec::new());
    let (mut unreadable, mut not_in_container, mut served_differs) = (0, 0, 0);
    let mut shapes: BTreeMap<String, usize> = BTreeMap::new();
    for file_id in ids {
        let Ok(stored) = archive.read_plain(file_id) else {
            continue;
        };
        if !stored.starts_with(b"ATTX") {
            continue;
        }
        let Ok(image) = AtexImage::parse(&stored, DEFAULT_DIMENSION_CAP) else {
            unreadable += 1;
            continue;
        };
        let desc = image.desc();
        *shapes
            .entry(format!("{:?} {}x{}", desc.format, desc.width, desc.height))
            .or_default() += 1;
        let mut level0 = vec![0u8; usize::try_from(desc.level_bytes(0)).unwrap_or(0)];
        if image.decode_level_into(0, &mut level0).is_err() {
            unreadable += 1;
            continue;
        }
        let synthetic = encode_attx(desc.format, desc.width, desc.height, &[&level0]);
        let away = bloat_attx(&synthetic);
        let even = bloat_attx_as(&synthetic, IntensityRounding::HalfEven);
        if ![&away, &even].contains(&&Some(stored.clone())) {
            neither.push(file_id);
        }
        from_level0.add(file_id, away, &stored);
        half_even.add(file_id, even, &stored);
        if let Some(container) = &served {
            match container.read(eden_core::AssetId::from_raw(u64::from(file_id))) {
                Ok(bytes) => {
                    if bytes != synthetic {
                        served_differs += 1;
                    }
                    from_served.add(file_id, bloat_attx(&bytes), &stored);
                }
                Err(_) => not_in_container += 1,
            }
        }
    }
    println!("\n=== ATTX bloat vs stored files ({}) ===", path.display());
    println!("shapes {shapes:?} unreadable {unreadable}");
    from_level0.print("from level 0, half away");
    half_even.print("from level 0, half even");
    if served.is_some() {
        println!(
            "served container: absent {not_in_container}, served != level-0 ATTX {served_differs}"
        );
        from_served.print("from the served form");
    }
    assert!(from_level0.files > 0, "control failed: no ATTX read");
    assert!(neither.is_empty(), "tiles of neither rounding: {neither:?}");
}
