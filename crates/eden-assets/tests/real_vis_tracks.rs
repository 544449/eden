//! Visibility tracks against **real retail bytes**: which models hide
//! submodels in their default state, and on which maps they stand.
//!
//! Counts only, never content.
//!
//! ```text
//! EDEN_GAME_DAT=<archive> cargo test -p eden-assets --test all -- real_vis_tracks:: --ignored --nocapture
//! ```
//!
//! `#[ignore]`d for the 4.2 GB archive; `EDEN_REQUIRE_GAME_DAT=1` turns a skip
//! into a failure.

// Census counters and indexing into a table this file built.
#![allow(
    clippy::expect_used,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;

use eden_assets::animation::vis::{DefaultState, VisError, default_state};
use eden_assets::map::{ChunkTag, MapChunks, PropsChunk};
use eden_container::legacy::LegacyArchive;
use eden_core::SourceKey;

use crate::common::{announce_skip, ffna_type, leading_u32, path_table, plaintext};

const FFNA_TYPES_MODEL: [u8; 2] = [0x02, 0x08];
const FFNA_TYPE_MAP: u8 = 0x03;
const GEOMETRY: u32 = 0x0FA0;
const SKELETON: u32 = 0x0FA1;
const TEXTURE_TABLE: u32 = 0x0FA5;

#[derive(Default)]
struct Census {
    models: usize,
    with_tracks: usize,
    other_file: usize,
    evaluated: usize,
    errors: BTreeMap<String, usize>,
    /// Model id -> (geoset count, hidden submodel indices), for models that
    /// hide at least one submodel by default.
    hiding: BTreeMap<u32, (u32, BTreeSet<u32>)>,
    hidden_per_model: BTreeMap<usize, usize>,
    hidden_past_geosets: usize,
    track_counts: BTreeMap<u32, usize>,
    /// Map id -> prop model ids placed on it.
    map_models: BTreeMap<u32, BTreeSet<u32>>,
}

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
#[allow(clippy::too_many_lines)]
fn default_state_census_over_retail() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return;
    };
    let file = match File::open(&path) {
        Ok(f) => f,
        Err(e) => {
            announce_skip(&format!("{}: {e}", path.display()));
            return;
        }
    };
    let mut archive = LegacyArchive::open(file).expect("parse Gw.dat");
    let ids: Vec<(u32, u16)> = archive
        .directory_records()
        .filter_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| (r.file_id, u16::from(e.stream_index)))
        })
        .collect();

    let mut c = Census::default();
    let mut seen = BTreeSet::new();
    for (file_id, stream) in ids {
        if !seen.insert(file_id) {
            continue;
        }
        let Ok(raw) = archive.read_raw(SourceKey::Archive { file_id, stream }) else {
            continue;
        };
        let Some(plain) = plaintext(raw) else {
            continue;
        };
        match ffna_type(&plain) {
            Some(t) if FFNA_TYPES_MODEL.contains(&t) => record_model(&mut c, file_id, &plain),
            Some(FFNA_TYPE_MAP) => record_map(&mut c, file_id, &plain),
            _ => {}
        }
    }

    println!(
        "models {} | with vis tracks {} | sequence 0 in another file {} | evaluated {} | \
         hiding >= 1 submodel by default {}",
        c.models,
        c.with_tracks,
        c.other_file,
        c.evaluated,
        c.hiding.len()
    );
    println!("errors {:?}", c.errors);
    println!("hidden submodels per hiding model {:?}", c.hidden_per_model);
    println!(
        "hidden indices past the geoset count {}",
        c.hidden_past_geosets
    );
    println!("track counts {:?}", c.track_counts);
    let mut maps: Vec<(u32, Vec<u32>)> = c
        .map_models
        .iter()
        .map(|(map, models)| {
            (
                *map,
                models
                    .iter()
                    .copied()
                    .filter(|m| c.hiding.contains_key(m))
                    .collect(),
            )
        })
        .filter(|(_, m): &(u32, Vec<u32>)| !m.is_empty())
        .collect();
    maps.sort_by_key(|(_, m)| std::cmp::Reverse(m.len()));
    println!(
        "maps with a hiding prop: {} of {}",
        maps.len(),
        c.map_models.len()
    );
    for map_id in [292_251u32, 216_012, 33_665] {
        let hits = maps
            .iter()
            .find(|(id, _)| *id == map_id)
            .map(|(_, m)| m.clone());
        println!("  map {map_id}: hiding models {hits:?}");
    }
    for (map, models) in maps.iter().take(8) {
        let sample: Vec<String> = models
            .iter()
            .take(5)
            .map(|m| {
                let (geosets, hidden) = &c.hiding[m];
                format!("{m} hides {hidden:?} of {geosets}")
            })
            .collect();
        println!(
            "  map {map}: {} hiding models, e.g. {sample:?}",
            models.len()
        );
    }

    assert!(
        c.with_tracks > 0,
        "no model authors vis tracks; the sweep read nothing"
    );
    assert!(c.evaluated > 0, "no default state was evaluated");
    assert!(
        c.errors.is_empty(),
        "models whose vis data would not decode: {:?}",
        c.errors
    );
}

fn record_model(c: &mut Census, file_id: u32, plain: &[u8]) {
    let Ok(chunks) = MapChunks::parse(plain) else {
        return;
    };
    let (mut geometry, mut skeleton, mut names) = (None, None, 0u32);
    for chunk in chunks.iter() {
        match chunk.id.raw() {
            GEOMETRY => geometry = Some(chunk.bytes),
            SKELETON => skeleton = Some(chunk.bytes),
            TEXTURE_TABLE => names = leading_u32(chunk.bytes).unwrap_or(0),
            _ => {}
        }
    }
    let (Some(geometry), Some(skeleton)) = (geometry, skeleton) else {
        return;
    };
    c.models += 1;
    let tracks = leading_u32(skeleton.get(0x38..).unwrap_or(&[])).unwrap_or(0);
    if tracks != 0 {
        *c.track_counts.entry(tracks).or_default() += 1;
    }
    match default_state(skeleton, geometry, names) {
        Ok(DefaultState::NoTracks) => {}
        Ok(DefaultState::OtherFile { .. }) => {
            c.with_tracks += 1;
            c.other_file += 1;
        }
        Ok(DefaultState::Evaluated(hidden)) => {
            c.with_tracks += 1;
            c.evaluated += 1;
            let geosets = leading_u32(geometry.get(0x44..).unwrap_or(&[])).unwrap_or(0);
            let past = hidden.submodels.iter().filter(|&&i| i >= geosets).count();
            c.hidden_past_geosets += past;
            if !hidden.submodels.is_empty() {
                *c.hidden_per_model
                    .entry(hidden.submodels.len())
                    .or_default() += 1;
                c.hiding.insert(file_id, (geosets, hidden.submodels));
            }
        }
        Err(e) => {
            let key = match e {
                VisError::Skeleton(s) => format!("skeleton: {s}"),
                other => format!("{other}"),
            };
            *c.errors.entry(key).or_default() += 1;
        }
    }
}

fn record_map(c: &mut Census, map_id: u32, plain: &[u8]) {
    let Ok(chunks) = MapChunks::parse(plain) else {
        return;
    };
    let mut data = None;
    let mut names = None;
    for chunk in chunks.by_tag(ChunkTag::Props) {
        if chunk.id.is_path_table() {
            names = Some(chunk.bytes);
        } else {
            data = Some(chunk.bytes);
        }
    }
    let (Some(data), Some(names)) = (data, names) else {
        return;
    };
    let Ok(props) = PropsChunk::parse(data) else {
        return;
    };
    let Some(table) = path_table(names) else {
        return;
    };
    let models = c.map_models.entry(map_id).or_default();
    for prop in &props.props {
        if let Some(Some(id)) = table.get(usize::from(prop.filename_index)) {
            models.insert(*id);
        }
    }
}
