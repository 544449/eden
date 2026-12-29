//! Prop animation on three of the game's maps: which placed models move in sequence 0, which
//! carry billboard slots, and whether the evaluator stays finite across a whole loop. Fails
//! also when a model with still keys moves or is not at rest at t=0.
//!
//! ```text
//! EDEN_GAME_DAT=<archive> cargo test -p eden-assets --test all -- real_prop_animation:: --ignored --nocapture
//! ```
//!
//! `#[ignore]`d for the game's archive; `EDEN_REQUIRE_GAME_DAT=1` turns a skip into a failure.
//!
//! `eden-client`'s map path draws a prop's geosets with no skeleton (the identity palette), so
//! the t=0 check is "sequence 0's first pose is the identity".

// Census counters and indexing into tables this file built.
#![allow(
    clippy::expect_used,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    clippy::too_many_lines,
    clippy::struct_excessive_bools,
    reason = "a census record: one flag per question asked of the model"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;

use eden_assets::map::{ChunkTag, MapChunks, PropsChunk};
use eden_assets::model::billboard::ViewBases;
use eden_assets::model::pose::{Pose, SequencePlayback};
use eden_assets::model::{
    PROP_DEFAULT_FLAGS, PoseMatrix, Skeleton, group_palette, locate_geoset_array,
};
use eden_container::legacy::LegacyArchive;
use eden_core::SourceKey;
use eden_particles::clock::seconds_to_ticks;

use crate::common::{announce_skip, leading_u32, path_table, plaintext};

const MAPS: [u32; 3] = [292_251, 113_021, 33_665];
const GEOMETRY: u32 = 0x0FA0;
const SKELETON: u32 = 0x0FA1;
const TEXTURE_TABLE: u32 = 0x0FA5;
/// A matrix element that moved by more than this counts as motion.
const MOVE_EPS: f32 = 1e-4;
/// The loop is walked at 60 fps, capped so one pathological window cannot
/// stall the run; the cap is reported.
const MAX_STEPS: usize = 6_000;

/// What one prop model does under sequence 0.
#[derive(Clone, Copy, Default, Debug)]
struct ModelVerdict {
    parsed: bool,
    transforms: usize,
    /// Some track has two keys with different values.
    keys_differ: bool,
    /// Sequence 0 starts playing (local, non-empty window, sane loop point).
    playable: bool,
    /// Why not, when `keys_differ`: 0 none, 1 no sequence 0, 2 another file,
    /// 3 refused by `SequencePlayback::start` for its window.
    unplayable: u8,
    /// The palette changes somewhere inside sequence 0's window.
    moves: bool,
    /// Sequence 0's first pose is not the identity (today's draw).
    start_not_identity: bool,
    /// Sequence 0's first pose differs from `Pose::rest` (the first key).
    start_not_rest: bool,
    billboard_transforms: usize,
    billboard_slots: usize,
    non_finite: bool,
    capped: bool,
    geosets: usize,
    multi_group_geosets: usize,
    multi_id_groups: usize,
    palette_errors: usize,
}

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn prop_animation_census_on_three_maps() {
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
    let streams: BTreeMap<u32, u16> = archive
        .directory_records()
        .filter_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| (r.file_id, u16::from(e.stream_index)))
        })
        .collect();
    let mut read = |file_id: u32| -> Option<Vec<u8>> {
        let stream = *streams.get(&file_id)?;
        plaintext(
            archive
                .read_raw(SourceKey::Archive { file_id, stream })
                .ok()?,
        )
    };

    let mut verdicts: BTreeMap<u32, ModelVerdict> = BTreeMap::new();
    let mut maps_seen = 0;
    let mut totals = ModelVerdict::default();
    for map in MAPS {
        let Some(plain) = read(map) else {
            println!("map {map}: not in this archive");
            continue;
        };
        let Some(instances) = map_instances(&plain) else {
            println!("map {map}: no props chunk");
            continue;
        };
        maps_seen += 1;
        let mut inst = BTreeMap::<&str, usize>::new();
        let models: BTreeSet<u32> = instances.iter().copied().collect();
        for &model in &models {
            if let std::collections::btree_map::Entry::Vacant(slot) = verdicts.entry(model) {
                slot.insert(read(model).map_or_default(|b| judge(&b)));
            }
        }
        for model in &instances {
            let v = verdicts[model];
            let mut bump = |k| *inst.entry(k).or_default() += 1;
            bump("instances");
            if v.parsed {
                bump("with skeleton");
            }
            if v.keys_differ {
                bump("keys differ");
            }
            if v.moves {
                bump("MOVE in seq 0");
            }
            if v.start_not_identity {
                bump("seq0 start != identity");
            }
            if v.billboard_slots > 0 {
                bump("billboard slots");
            }
        }
        let count =
            |f: fn(&ModelVerdict) -> bool| models.iter().filter(|m| f(&verdicts[m])).count();
        println!(
            "map {map}: models {} | skeleton {} | keys differ {} | playable seq0 {} | MOVE {} | \
             seq0 start != identity {} | seq0 start != rest {} | billboard models {} \
             (slots {}, transforms {}) | multi-group geosets {} | multi-id groups {}",
            models.len(),
            count(|v| v.parsed),
            count(|v| v.keys_differ),
            count(|v| v.playable),
            count(|v| v.moves),
            count(|v| v.start_not_identity),
            count(|v| v.start_not_rest),
            count(|v| v.billboard_transforms > 0),
            models
                .iter()
                .map(|m| verdicts[m].billboard_slots)
                .sum::<usize>(),
            models
                .iter()
                .map(|m| verdicts[m].billboard_transforms)
                .sum::<usize>(),
            models
                .iter()
                .map(|m| verdicts[m].multi_group_geosets)
                .sum::<usize>(),
            models
                .iter()
                .map(|m| verdicts[m].multi_id_groups)
                .sum::<usize>(),
        );
        println!("  instances {inst:?}");
        let mut why = BTreeMap::<u8, usize>::new();
        for m in &models {
            let v = verdicts[m];
            if v.keys_differ && !v.playable {
                *why.entry(v.unplayable).or_default() += 1;
            }
        }
        println!("  keyed but seq0 unplayable (1 none, 2 other file, 3 window) {why:?}");
        println!(
            "  held still but not identity at seq0 start {} | moving but identity at start {}",
            count(|v| v.start_not_identity && !v.keys_differ),
            count(|v| v.moves && !v.start_not_identity),
        );
        let moving: Vec<u32> = models
            .iter()
            .copied()
            .filter(|m| verdicts[m].moves)
            .take(12)
            .collect();
        println!("  moving models (sample) {moving:?}");
        let bb: Vec<u32> = models
            .iter()
            .copied()
            .filter(|m| verdicts[m].billboard_transforms > 0)
            .take(12)
            .collect();
        println!("  billboard models (sample) {bb:?}");
    }
    for v in verdicts.values() {
        totals.non_finite |= v.non_finite;
        totals.palette_errors += v.palette_errors;
        totals.capped |= v.capped;
    }
    let capped: Vec<u32> = verdicts
        .iter()
        .filter(|(_, v)| v.capped)
        .map(|(m, _)| *m)
        .collect();
    println!("walks capped at {MAX_STEPS} steps: {capped:?}");

    assert!(maps_seen > 0, "none of {MAPS:?} was readable");
    assert!(
        verdicts.values().any(|v| v.parsed),
        "no prop model carried a 0x0FA1 skeleton; the sweep read nothing"
    );
    let bad: Vec<u32> = verdicts
        .iter()
        .filter(|(_, v)| v.non_finite)
        .map(|(m, _)| *m)
        .collect();
    assert!(bad.is_empty(), "non-finite pose across a loop: {bad:?}");
    assert_eq!(
        totals.palette_errors, 0,
        "a geoset's groups did not resolve"
    );
    // A static prop must not move: a model whose tracks all hold still must
    // evaluate to one pose for the whole window.
    let phantom: Vec<u32> = verdicts
        .iter()
        .filter(|(_, v)| v.moves && !v.keys_differ)
        .map(|(m, _)| *m)
        .collect();
    assert!(
        phantom.is_empty(),
        "motion without a moving key: {phantom:?}"
    );
    // Where a model's keys hold still, sequence 0's first pose must be the identity.
    let drifted: Vec<u32> = verdicts
        .iter()
        .filter(|(_, v)| v.start_not_identity && !v.keys_differ)
        .map(|(m, _)| *m)
        .collect();
    assert!(
        drifted.is_empty(),
        "a still model is not at rest at t=0: {drifted:?}"
    );
}

/// Evaluates one model file.
fn judge(plain: &[u8]) -> ModelVerdict {
    let mut v = ModelVerdict::default();
    let Ok(chunks) = MapChunks::parse(plain) else {
        return v;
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
    let Some(skeleton) = skeleton.and_then(|b| Skeleton::parse(b).ok()) else {
        return v;
    };
    v.parsed = true;
    v.transforms = skeleton.transforms().len();
    v.keys_differ = skeleton.transforms().iter().any(|t| {
        differs(t.position().values())
            || differs(t.rotation().values())
            || differs(t.scale().values())
    });

    let Ok(rest) = Pose::rest(&skeleton) else {
        v.non_finite = true;
        return v;
    };
    v.billboard_transforms = rest.billboard_count();
    v.billboard_slots = rest.billboard_slots().len();

    let view = ViewBases::from_direction([0.6, -0.7, 0.35]).expect("a horizontal component");
    let root = PoseMatrix::IDENTITY;
    let geosets: Vec<_> = geometry
        .and_then(|g| locate_geoset_array(g, names).ok())
        .and_then(|a| a.geosets().ok())
        .map_or_default(|w| w.filter_map(Result::ok).collect());
    v.geosets = geosets.len();
    for g in &geosets {
        let groups = g.groups();
        if groups.group_count() > 1 {
            v.multi_group_geosets += 1;
        }
        v.multi_id_groups += groups.transform_counts().iter().filter(|&&n| n > 1).count();
    }

    let Some(mut play) = SequencePlayback::default_for_prop(&skeleton) else {
        v.unplayable = match skeleton.sequence(0) {
            None => 1,
            Some(s) if !s.is_local() => 2,
            Some(_) => 3,
        };
        return v;
    };
    v.playable = true;
    let Ok(first) = Pose::at_sequence(&skeleton, &play) else {
        v.non_finite = true;
        return v;
    };
    v.start_not_identity = first
        .palette()
        .iter()
        .any(|m| !same(*m, PoseMatrix::IDENTITY));
    v.start_not_rest = first
        .palette()
        .iter()
        .zip(rest.palette())
        .any(|(a, b)| !same(*a, *b));

    // One full loop at 60 fps, plus the intro: until the clock has wrapped
    // once, or the step cap.
    let dt = i32::try_from(seconds_to_ticks(1.0 / 60.0)).expect("one frame fits");
    let mut wrapped = false;
    let mut steps = 0;
    while !wrapped && steps < MAX_STEPS {
        let before = play.tick();
        let _ = play.advance(dt, PROP_DEFAULT_FLAGS);
        wrapped = play.tick() < before;
        steps += 1;
        let Ok(p) = Pose::at_tick_viewed(&skeleton, play.tick(), root, Some(&view)) else {
            v.non_finite = true;
            return v;
        };
        if !p.world_matrices().iter().all(finite) {
            v.non_finite = true;
        }
        let Ok(plain) = Pose::at_sequence(&skeleton, &play) else {
            v.non_finite = true;
            return v;
        };
        if !plain.world_matrices().iter().all(finite) {
            v.non_finite = true;
        }
        if plain
            .palette()
            .iter()
            .zip(first.palette())
            .any(|(a, b)| !same(*a, *b))
        {
            v.moves = true;
        }
        for g in &geosets {
            match group_palette(g.groups(), &p) {
                Ok(pal) if pal.iter().all(finite) => {}
                Ok(_) => v.non_finite = true,
                Err(_) => v.palette_errors += 1,
            }
        }
    }
    v.capped = !wrapped;
    v
}

fn differs<const N: usize>(mut values: impl Iterator<Item = [f32; N]>) -> bool {
    let Some(first) = values.next() else {
        return false;
    };
    values.any(|x| x.iter().zip(first).any(|(a, b)| (a - b).abs() > MOVE_EPS))
}

fn same(a: PoseMatrix, b: PoseMatrix) -> bool {
    a.rows
        .iter()
        .flatten()
        .zip(b.rows.iter().flatten())
        .all(|(x, y)| (x - y).abs() <= MOVE_EPS * (1.0 + y.abs()))
}

fn finite(m: &PoseMatrix) -> bool {
    m.rows.iter().flatten().all(|x| x.is_finite())
}

/// Every placed instance's model file id, one entry per instance.
fn map_instances(plain: &[u8]) -> Option<Vec<u32>> {
    let chunks = MapChunks::parse(plain).ok()?;
    let mut data = None;
    let mut names = None;
    for chunk in chunks.by_tag(ChunkTag::Props) {
        if chunk.id.is_path_table() {
            names = Some(chunk.bytes);
        } else {
            data = Some(chunk.bytes);
        }
    }
    let props = PropsChunk::parse(data?).ok()?;
    let table = path_table(names?)?;
    Some(
        props
            .props
            .iter()
            .filter_map(|p| table.get(usize::from(p.filename_index)).copied().flatten())
            .collect(),
    )
}
