//! Retail measurement: the clouds an agent model's sequences carry.
//!
//! ```text
//! EDEN_GAME_DAT=<archive> cargo test -p eden-client --lib -- --ignored --nocapture agent_cloud_survey
//! ```

#![allow(
    clippy::arithmetic_side_effects,
    clippy::print_stdout,
    clippy::too_many_lines,
    clippy::expect_used,
    reason = "a retail measurement that reports by printing"
)]

use std::collections::{BTreeMap, BTreeSet};

use eden_assets::animation::constant_anim::read_constant_tracks;
use eden_assets::map::MapChunks;
use eden_assets::material::GEOMETRY_CHUNK_ID;
use eden_assets::particles::ParticleClouds;

use crate::geometry::{decode_model_parts, fetch_runtime_form};
use crate::props::animation::ModelRig;

fn raw(id: eden_assets::map::ChunkId) -> u32 {
    id.base.id() | (u32::from(id.variant) << 24) | (u32::from(id.stage) << 28)
}

pub(super) fn open() -> Option<(
    eden_store::LegacyArchiveSource,
    eden_container::legacy::LegacyArchive<std::fs::File>,
)> {
    let opened = std::env::var_os("EDEN_GAME_DAT").and_then(|path| {
        let path = std::path::PathBuf::from(path);
        Some((
            eden_store::LegacyArchiveSource::open(&path).ok()?,
            eden_container::legacy::LegacyArchive::open_path(&path).ok()?,
        ))
    });
    if opened.is_none() {
        announce_skip();
    }
    opened
}

/// `EDEN_REQUIRE_GAME_DAT=1` turns a missing archive into a failure.
fn announce_skip() {
    let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1");
    assert!(
        !required,
        "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is unset or will not open"
    );
    println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT unset or will not open");
}

/// No retail particle cloud is refused (`clouds::refusal`). Every model
/// file whose geometry chunk carries a cloud is decoded the way the agent
/// loader decodes it (the materials' colour-ramp link) against its own
/// skeleton's ramps, and each cloud is put to the refusal. Prints the
/// refusals per reason, the smallest emitter period and the largest
/// `lifetime.max / period`, the number `clouds::MAX_PARTICLES_PER_LIFETIME`
/// is set from.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB)"]
fn agent_cloud_survey() {
    let Some((source, archive)) = open() else {
        return;
    };
    let mut slots = BTreeSet::new();
    let ids: Vec<u32> = archive
        .directory_records()
        .filter(|r| slots.insert(r.mft_index))
        .map(|r| r.file_id)
        .collect();
    let (mut files, mut undecoded, mut clouds, mut emitters) = (0_usize, 0_usize, 0_usize, 0_usize);
    let mut refused: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut min_period = (f32::INFINITY, 0_u32);
    let mut max_ratio = (0.0_f32, 0_u32, 0.0_f32, 0.0_f32);
    for id in ids {
        let Ok(form) = fetch_runtime_form(&source, id) else {
            continue;
        };
        let Ok(chunks) = MapChunks::parse(&form) else {
            continue;
        };
        let Some(geometry) = chunks.iter().find(|c| raw(c.id) == GEOMETRY_CHUNK_ID) else {
            continue;
        };
        let Ok(raw_table) = ParticleClouds::of_geometry_chunk(geometry.bytes) else {
            continue;
        };
        if raw_table.clouds.is_empty() {
            continue;
        }
        files += 1;
        let mut rig = ModelRig {
            cloth: true,
            ..ModelRig::default()
        };
        // A model that will not decode never builds its clouds; its table
        // is still put to the refusal, without a colour ramp.
        let decoded = decode_model_parts(&source, id, &form, None, &mut Vec::new(), Some(&mut rig));
        let tables: Vec<(ParticleClouds, Vec<Option<u32>>)> = if decoded.is_ok() {
            rig.clouds
                .into_iter()
                .map(|s| (s.table, s.looks.iter().map(|l| l.ramp_id).collect()))
                .collect()
        } else {
            undecoded += 1;
            let ramps = vec![None; raw_table.clouds.len()];
            vec![(raw_table, ramps)]
        };
        let colours = rig
            .skeleton
            .as_deref()
            .and_then(read_constant_tracks)
            .unwrap_or_default()
            .colours;
        for (table, ramps) in &tables {
            for (index, (record, ramp_id)) in table.clouds.iter().zip(ramps).enumerate() {
                clouds += 1;
                let own = || {
                    table
                        .emitters
                        .iter()
                        .zip(&table.emitter_order)
                        .filter(move |(_, order)| usize::from(order.cloud) == index)
                        .map(|(e, _)| e)
                };
                for e in own() {
                    emitters += 1;
                    if e.period < min_period.0 {
                        min_period = (e.period, id);
                    }
                    let ratio = record.lifetime.max / e.period;
                    if ratio > max_ratio.0 {
                        max_ratio = (ratio, id, record.lifetime.max, e.period);
                    }
                }
                let colour = ramp_id.and_then(|ramp| colours.iter().find(|c| c.id == ramp));
                if let Some(why) = super::clouds::refusal(record, own(), colour) {
                    *refused.entry(why).or_default() += 1;
                    println!("  refused: file {id} cloud {index}: {why}");
                }
            }
        }
    }
    println!(
        "files with clouds {files} (undecoded {undecoded}), clouds {clouds}, emitters {emitters}"
    );
    println!(
        "min period {} (file {}), max lifetime.max / period {} (file {}: {} / {})",
        min_period.0, min_period.1, max_ratio.0, max_ratio.1, max_ratio.2, max_ratio.3
    );
    println!("refused per reason: {refused:?}");
    assert!(clouds > 0 && emitters > 0, "the sweep reached no cloud");
    assert!(refused.is_empty(), "retail clouds refused: {refused:?}");
}
