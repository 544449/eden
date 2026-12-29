//! Reader refusals by format and version:
//! every file of a retail archive and, with `EDEN_SERVED_CONTAINERS`
//! (comma-separated, read only), the same ids in served containers, through
//! Eden's parsers —
//!
//! - a stage-2 map (`ffna` type 3, the archive stream 1): each variant-0 chunk
//!   through its chunk parser;
//! - a model (`ffna` type 2 or 5, its served form): `bloat_model`;
//! - `ATEX` / `ATTX`: `AtexImage::parse` and level 0's decode;
//! - `AMAT`: `AmatFile::parse`.
//!
//! Prints refusal counts per class (the parser's message), file ids for the
//! first few; no byte of the publisher content. Served files are split by whether
//! they are the bytes the archive holds under the same id.
//!
//! **In the full archive**: no refusal on any archive file or on any served file
//! equal to it, except 759 / 441 models with no `0x0BB8` (`NoGeometry`, not a
//! version). Every version refusal is on a served file that differs from the
//! archive (another revision), and the game refuses each too: `.amat` version 3
//! (326), model geometry of an older layout (1,565), map props v13–15.
//!
//! ```text
//! cargo test --release -p eden-assets --test all -- real_version_census:: --ignored --nocapture
//! ```
//!
//! # Why this file may name `eden-container`
//!
//! A `[dev-dependency]` of `eden-assets`, exempt from the edge table by
//! design (the crate-boundary check).

#![allow(
    clippy::arithmetic_side_effects,
    reason = "a census over one archive: counters"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;

use eden_assets::map::sky::EnvironmentChunk;
use eden_assets::map::{
    ChunkTag, CubeMapChunk, LightChunk, Locations, LocationsFraming, MapChunks, MapParameters,
    Mission, OccludersChunk, PathChunk, PropsChunk, SightChunk, SoundChunk, TerrainChunk,
    ZonesChunk,
};
use eden_assets::material::amat::AmatFile;
use eden_assets::model::bloat::bloat_model;
use eden_assets::texture::attx_bloat::bloat_attx;
use eden_assets::texture::bloat::bloat_atex;
use eden_assets::texture::{AtexImage, DEFAULT_DIMENSION_CAP};
use eden_container::legacy::LegacyArchive;

const EXAMPLES: usize = 4;

#[derive(Default)]
struct Census {
    /// Files or chunks read, per format.
    read: BTreeMap<String, usize>,
    /// Refusals per `format: message`, with example ids.
    refused: BTreeMap<String, (usize, Vec<u32>)>,
}

impl Census {
    fn note<E: std::fmt::Display>(&mut self, format: &str, id: u32, result: Result<(), E>) {
        *self.read.entry(format.to_owned()).or_default() += 1;
        if let Err(e) = result {
            let entry = self.refused.entry(format!("{format}: {e}")).or_default();
            entry.0 += 1;
            if entry.1.len() < EXAMPLES {
                entry.1.push(id);
            }
        }
    }

    fn print(&self, what: &str) {
        println!("\n=== {what} ===");
        println!("read {:?}", self.read);
        for (class, (n, ids)) in &self.refused {
            let ids: Vec<String> = ids.iter().map(|i| format!("{i:#x}")).collect();
            println!("  {n:>6}  {class}  e.g. {ids:?}");
        }
    }
}

/// Each variant-0 chunk of a stage-2 map through its parser.
fn map_chunks(c: &mut Census, id: u32, bytes: &[u8]) {
    let Ok(chunks) = MapChunks::parse(bytes) else {
        c.note("map", id, Err("the ffna container would not parse"));
        return;
    };
    for chunk in chunks
        .iter()
        .filter(|k| k.id.variant == 0 && k.id.stage == 2)
    {
        let b = chunk.bytes;
        let (name, r) = match chunk.id.base {
            ChunkTag::Terrain => (
                "terrain",
                TerrainChunk::parse(b).map(drop).map_err(|x| x.to_string()),
            ),
            ChunkTag::Zones => (
                "zones",
                ZonesChunk::parse(b).map(drop).map_err(|x| x.to_string()),
            ),
            ChunkTag::Props => (
                "props",
                PropsChunk::parse(b).map(drop).map_err(|x| x.to_string()),
            ),
            ChunkTag::Mission => (
                "mission",
                Mission::parse(b).map(drop).map_err(|x| x.to_string()),
            ),
            ChunkTag::Path => (
                "path",
                PathChunk::parse(b).map(drop).map_err(|x| x.to_string()),
            ),
            ChunkTag::Environment => (
                "environment",
                EnvironmentChunk::parse(b)
                    .map(drop)
                    .map_err(|x| x.to_string()),
            ),
            ChunkTag::Locations => (
                "locations",
                Locations::parse(b, LocationsFraming::Sized)
                    .map(drop)
                    .map_err(|x| x.to_string()),
            ),
            ChunkTag::MapParameters => (
                "map parameters",
                MapParameters::parse(b).map(drop).map_err(|x| x.to_string()),
            ),
            ChunkTag::Light => (
                "light",
                LightChunk::parse(b).map(drop).map_err(|x| x.to_string()),
            ),
            ChunkTag::Sight => (
                "sight",
                SightChunk::parse(b).map(drop).map_err(|x| x.to_string()),
            ),
            ChunkTag::Sound => (
                "sound",
                SoundChunk::parse(b).map(drop).map_err(|x| x.to_string()),
            ),
            ChunkTag::CubeMap => (
                "cube map",
                CubeMapChunk::parse(b).map(drop).map_err(|x| x.to_string()),
            ),
            ChunkTag::Occluders => (
                "occluders",
                OccludersChunk::parse(b)
                    .map(drop)
                    .map_err(|x| x.to_string()),
            ),
            _ => continue,
        };
        c.note(&format!("map {name}"), id, r);
    }
}

/// A file's kind for the listing, by its magic.
fn kind(bytes: &[u8]) -> String {
    match (bytes.get(..4), bytes.get(4)) {
        (Some(b"ffna"), Some(2 | 5)) => "model".to_owned(),
        (Some(b"ffna"), Some(3)) => "map".to_owned(),
        (Some(b"ffna"), Some(t)) => format!("ffna{t}"),
        (Some(b"ATEX"), _) => "texture".to_owned(),
        (Some(b"ATTX"), _) => "terrain-texture".to_owned(),
        (Some(b"AMAT"), _) => "amat".to_owned(),
        (Some(m), _) if m.iter().all(u8::is_ascii_alphanumeric) => {
            String::from_utf8_lossy(m).into_owned()
        }
        _ => "other".to_owned(),
    }
}

/// One served-form file by its magic.
fn served_form(c: &mut Census, id: u32, bytes: &[u8]) {
    if bytes.starts_with(b"ffna") {
        match bytes.get(4) {
            Some(2 | 5) => c.note(
                "model (bloat)",
                id,
                bloat_model(bytes).map(drop).map_err(|e| format!("{e:?}")),
            ),
            Some(3) => {
                *c.read
                    .entry("map (stage 1, not parsed here)".to_owned())
                    .or_default() += 1;
            }
            _ => {}
        }
    } else if bytes.starts_with(b"ATEX") || bytes.starts_with(b"ATTX") {
        let r = AtexImage::parse(bytes, DEFAULT_DIMENSION_CAP).and_then(|image| {
            let len = usize::try_from(image.desc().level_bytes(0)).unwrap_or(0);
            image.decode_level_into(0, &mut vec![0u8; len]).map(drop)
        });
        c.note("texture", id, r);
    } else if bytes.starts_with(b"AMAT") {
        c.note("amat", id, AmatFile::parse(bytes).map(drop));
    }
}

#[test]
#[ignore = "needs a retail Gw.dat"]
fn reader_refusals_by_format_and_version() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        not_required();
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT not set");
        return;
    };
    let Some(mut archive) = File::open(&path)
        .ok()
        .and_then(|f| LegacyArchive::open(f).ok())
    else {
        not_required();
        println!("SKIPPED -- NOT A PASS: {} is unusable", path.display());
        return;
    };
    let served: Vec<_> = std::env::var("EDEN_SERVED_CONTAINERS")
        .unwrap_or_default()
        .split(',')
        .filter(|p| !p.is_empty())
        .map(|p| {
            eden_container::Container::open(std::path::Path::new(p)).expect("a served container")
        })
        .collect();
    // `EDEN_LIST_OLD=1`: one `old-revision <kind> <id>` line per served file
    // whose bytes differ from the archive's (the explore listing).
    let list = std::env::var_os("EDEN_LIST_OLD").is_some_and(|v| v == "1");
    let mut seen = BTreeSet::new();
    let ids: Vec<u32> = archive
        .directory_records()
        .filter(|r| seen.insert(r.mft_index))
        .map(|r| r.file_id)
        .collect();
    let (mut dat, mut same, mut older) = (Census::default(), Census::default(), Census::default());
    for id in ids {
        let s0 = archive.read_plain_stream(id, 0).ok();
        if let Some(s0) = &s0 {
            served_form(&mut dat, id, s0);
            if s0.starts_with(b"ffna")
                && s0.get(4) == Some(&3)
                && let Ok(s1) = archive.read_plain_stream(id, 1)
            {
                map_chunks(&mut dat, id, &s1);
            }
        }
        for container in &served {
            if let Ok(bytes) = container.read(eden_core::AssetId::from_raw(u64::from(id))) {
                // A texture is stored bloated (`service_form`): the same
                // revision is the one whose bloat is the archive's file.
                let stored = if bytes.starts_with(b"ATEX") {
                    bloat_atex(&bytes).ok()
                } else if bytes.starts_with(b"ATTX") {
                    bloat_attx(&bytes)
                } else {
                    None
                };
                let current = s0.as_deref() == Some(stored.as_deref().unwrap_or(&bytes[..]));
                if list && !current {
                    println!("old-revision {} {id:#x}", kind(&bytes));
                }
                let census = if current { &mut same } else { &mut older };
                served_form(census, id, &bytes);
            }
        }
    }
    dat.print(&format!("Gw.dat ({})", path.display()));
    if !served.is_empty() {
        same.print("served containers, the same bytes as Gw.dat stream 0");
        older.print("served containers, bytes that differ from Gw.dat stream 0 (another revision)");
    }
    assert!(!dat.read.is_empty(), "control failed: nothing read");
}

/// Fails a skip under `EDEN_REQUIRE_GAME_DAT=1`.
fn not_required() {
    assert!(
        std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_none_or(|v| v != "1"),
        "EDEN_REQUIRE_GAME_DAT=1 but this test's input is not available"
    );
}
