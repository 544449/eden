//! Retail measurement and gate: Eden's expansion of the container's
//! download form against the runtime form the archive stores.
//!
//! ```text
//! cargo test -p eden-client --lib -- --ignored --nocapture forms_dump
//! cargo test -p eden-client --lib -- --ignored --nocapture container_expansion_matches
//! cargo test -p eden-client --lib -- --ignored --nocapture expansion_survey
//! ```
//!
//! Needs Eden's container (`bootstrap_container_then_legacy`, read-only) and
//! `EDEN_GAME_DAT`.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::print_stdout,
    clippy::too_many_lines,
    clippy::expect_used,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "a retail measurement that reports by printing"
)]

use std::collections::BTreeMap;

use eden_assets::animation::merge::ADDITIONAL_FILES_CHUNK_ID;
use eden_assets::map::MapChunks;
use eden_assets::material::GEOMETRY_CHUNK_ID;
use eden_assets::model::{SKELETON_CHUNK_ID, SKELETON_HEADER_LEN, Skeleton};
use eden_core::AssetId;
use eden_store::{AssetSource, FetchRequest, block_on};

use crate::geometry::fetch_runtime_form;

/// A retail file id, pinned.
const DEFECT_MODEL: u32 = 270_415;

/// The default player skeleton file: 237 sequences in the archive.
const PLAYER_SKELETON: u32 = 15_018;

/// The skeleton files the pregame character cards' models reach in
/// the archive (the survey's input; `character_skeletons_are_skeleton_files`
/// checks each against the archive).
const CHARACTER_SKELETONS: [u32; 8] = [
    PLAYER_SKELETON,
    16_257,
    16_271,
    16_377,
    161_426,
    161_433,
    204_020,
    204_032,
];

/// Expanded-header offsets the survey counts sections by — `+0x38` vis
/// tracks, `+0x40` placed sounds, `+0x48` tex anims, `+0x52` deformers
/// (`eden_assets::animation::bloat`'s crate-private `OFF_*`). Test pins.
const SURVEY_SECTIONS: [(usize, &str); 4] = [
    (0x38, "vis"),
    (0x40, "sounds"),
    (0x48, "tex"),
    (0x52, "deformers"),
];

/// The key-block float tolerance: a value passes within this many last-place
/// steps **or** within [`MAX_KEY_ABS`]. The expansion computes
/// `cosf`/`sinf`/`sqrtf`, whose last bits differ between the client's C
/// runtime and Rust's `std` (`bloat_animation`'s docs); a quaternion component
/// near zero turns a rounding step into millions of ULPs, hence the absolute
/// bound. Every other byte of the chunk must be identical.
const MAX_KEY_ULPS: u64 = 16;

/// See [`MAX_KEY_ULPS`].
const MAX_KEY_ABS: f32 = 1e-6;

fn raw(id: eden_assets::map::ChunkId) -> u32 {
    id.base.id() | (u32::from(id.variant) << 24) | (u32::from(id.stage) << 28)
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn chunk_list(bytes: &[u8]) -> Vec<(u32, Vec<u8>)> {
    MapChunks::parse(bytes).map_or_else(
        |_| Vec::new(),
        |c| c.iter().map(|c| (raw(c.id), c.bytes.to_vec())).collect(),
    )
}

fn show(label: &str, bytes: &[u8]) {
    println!("    {label}: {} B fnv {:016x}", bytes.len(), fnv(bytes));
    for (id, payload) in chunk_list(bytes) {
        println!(
            "      {id:#06x} {:>9} {:016x}",
            payload.len(),
            fnv(&payload)
        );
    }
}

/// Distance in representable `f32`s between two values.
fn ulps(a: f32, b: f32) -> u64 {
    let key = |f: f32| {
        let bits = f.to_bits();
        if bits & 0x8000_0000 == 0 {
            i64::from(bits) + 0x8000_0000
        } else {
            0x8000_0000 - i64::from(bits & 0x7FFF_FFFF)
        }
    };
    key(a).abs_diff(key(b))
}

/// How an Eden `0x0FA1` compares with the archive's.
#[derive(Debug, PartialEq, Eq)]
enum Fa1Diff {
    /// Byte-identical.
    Identical,
    /// Identical outside the key blocks; inside them equal counts and ticks.
    /// `floats` differ at all, `beyond` of them by more than both bounds;
    /// `max_abs_e9` is the largest absolute difference in units of `1e-9`.
    KeyUlps {
        floats: usize,
        beyond: usize,
        max_abs_e9: u64,
    },
    /// Anything else.
    Differs(String),
}

impl Fa1Diff {
    fn passes(&self) -> bool {
        match self {
            Self::Identical => true,
            Self::KeyUlps { beyond, .. } => *beyond == 0,
            Self::Differs(_) => false,
        }
    }
}

/// Where the key blocks lie in a `0x0FA1`: from the first transform's
/// three-count head to the last transform's last byte.
fn key_region(chunk: &[u8], skeleton: &Skeleton<'_>) -> (usize, usize) {
    let base = chunk.as_ptr() as usize;
    let transforms = skeleton.transforms();
    match (transforms.first(), transforms.last()) {
        (Some(first), Some(last)) => {
            let start = first.track_bytes().as_ptr() as usize - base - 6;
            let end = last.track_bytes().as_ptr() as usize - base + last.track_bytes().len();
            (start, end)
        }
        _ => (0, 0),
    }
}

fn compare_fa1(eden: &[u8], retail: &[u8]) -> Fa1Diff {
    if eden == retail {
        return Fa1Diff::Identical;
    }
    if eden.len() != retail.len() {
        return Fa1Diff::Differs(format!("length {} vs {}", eden.len(), retail.len()));
    }
    let (Ok(a), Ok(b)) = (Skeleton::parse(eden), Skeleton::parse(retail)) else {
        return Fa1Diff::Differs("a side will not parse".to_owned());
    };
    let (ra, rb) = (key_region(eden, &a), key_region(retail, &b));
    if ra != rb {
        return Fa1Diff::Differs(format!("key region {ra:?} vs {rb:?}"));
    }
    let (start, end) = ra;
    if eden[..start] != retail[..start] || eden[end..] != retail[end..] {
        let at = eden
            .iter()
            .zip(retail)
            .enumerate()
            .find(|(i, (x, y))| (*i < start || *i >= end) && x != y)
            .map(|(i, _)| i);
        return Fa1Diff::Differs(format!("outside the key blocks at {at:#x?}"));
    }
    let (mut floats, mut beyond, mut max_abs) = (0usize, 0usize, 0f32);
    for (ta, tb) in a.transforms().iter().zip(b.transforms()) {
        if ta.key_counts() != tb.key_counts() {
            return Fa1Diff::Differs("key counts".to_owned());
        }
        let tracks = [
            (
                ta.position().times().collect::<Vec<_>>(),
                tb.position().times().collect::<Vec<_>>(),
                ta.position().values().flatten().collect::<Vec<_>>(),
                tb.position().values().flatten().collect::<Vec<_>>(),
            ),
            (
                ta.rotation().times().collect(),
                tb.rotation().times().collect(),
                ta.rotation().values().flatten().collect(),
                tb.rotation().values().flatten().collect(),
            ),
            (
                ta.scale().times().collect(),
                tb.scale().times().collect(),
                ta.scale().values().flatten().collect(),
                tb.scale().values().flatten().collect(),
            ),
        ];
        for (times_a, times_b, values_a, values_b) in tracks {
            if times_a != times_b {
                return Fa1Diff::Differs("key times".to_owned());
            }
            for (x, y) in values_a.iter().zip(&values_b) {
                if x.to_bits() != y.to_bits() {
                    floats += 1;
                    let abs = (x - y).abs();
                    max_abs = max_abs.max(abs);
                    if ulps(*x, *y) > MAX_KEY_ULPS && abs > MAX_KEY_ABS {
                        beyond += 1;
                    }
                }
            }
        }
    }
    Fa1Diff::KeyUlps {
        floats,
        beyond,
        max_abs_e9: f64::from(max_abs * 1e9).round() as u64,
    }
}

/// One file compared: every chunk of Eden's expansion against the archive's
/// runtime form.
#[derive(Debug)]
struct Verdict {
    fa1: Option<Fa1Diff>,
    /// Chunk ids present on one side only, or different in bytes, other than
    /// `0x0FA1` and `0x0FA0` (whose level-of-detail difference is known).
    other: Vec<u32>,
    /// `(eden, retail)` sequence counts.
    sequences: (u32, u32),
    /// The archive's `0x0FA1` header (empty without one), for the survey's
    /// section counts.
    stamps: Vec<u8>,
}

impl Verdict {
    fn passes(&self) -> bool {
        self.fa1.as_ref().is_none_or(Fa1Diff::passes) && self.other.is_empty()
    }
}

fn compare(eden: &[u8], retail: &[u8]) -> Verdict {
    let (mine, theirs) = (chunk_list(eden), chunk_list(retail));
    let get =
        |list: &[(u32, Vec<u8>)], id| list.iter().find(|(i, _)| *i == id).map(|(_, b)| b.clone());
    let fa1 = match (
        get(&mine, SKELETON_CHUNK_ID),
        get(&theirs, SKELETON_CHUNK_ID),
    ) {
        (Some(a), Some(b)) => Some(compare_fa1(&a, &b)),
        (None, None) => None,
        _ => Some(Fa1Diff::Differs("0x0FA1 on one side only".to_owned())),
    };
    let count = |list: &[(u32, Vec<u8>)]| {
        get(list, SKELETON_CHUNK_ID)
            .and_then(|b| Skeleton::parse(&b).ok().map(|s| s.sequence_count()))
            .unwrap_or(0)
    };
    let mut other = Vec::new();
    let ids: std::collections::BTreeSet<u32> =
        mine.iter().chain(&theirs).map(|(i, _)| *i).collect();
    for id in ids {
        if id == SKELETON_CHUNK_ID || id == GEOMETRY_CHUNK_ID {
            continue;
        }
        if get(&mine, id) != get(&theirs, id) {
            other.push(id);
        }
    }
    Verdict {
        fa1,
        other,
        sequences: (count(&mine), count(&theirs)),
        stamps: get(&theirs, SKELETON_CHUNK_ID)
            .map_or_default(|b| b.into_iter().take(SKELETON_HEADER_LEN).collect()),
    }
}

struct Sources {
    container: eden_store::ReadOnlyProvisioning,
    game_dat: eden_store::LegacyArchiveSource,
    archive: eden_container::legacy::LegacyArchive<std::fs::File>,
}

fn open() -> Option<Sources> {
    let chain = match eden_store::bootstrap_container_then_legacy(None, None) {
        Ok(chain) => chain,
        Err(error) => {
            crate::retail_dat::skip(&format!("the container will not open: {error:?}"));
            return None;
        }
    };
    let opened = std::env::var_os("EDEN_GAME_DAT").and_then(|path| {
        let path = std::path::PathBuf::from(path);
        Some((
            eden_store::LegacyArchiveSource::open(&path).ok()?,
            eden_container::legacy::LegacyArchive::open_path(&path).ok()?,
        ))
    });
    let Some((game_dat, archive)) = opened else {
        crate::retail_dat::skip("EDEN_GAME_DAT is unset or will not open");
        return None;
    };
    Some(Sources {
        container: chain,
        game_dat,
        archive,
    })
}

/// Eden's expansion of the container's copy of `id` against the archive's
/// head stream, or why there is nothing to compare.
fn verdict(s: &mut Sources, id: u32) -> Result<Verdict, String> {
    let retail = s
        .archive
        .read_plain(id)
        .map_err(|e| format!("archive: {e}"))?;
    let theirs = chunk_list(&retail);
    if !theirs
        .iter()
        .any(|(i, _)| *i == SKELETON_CHUNK_ID || *i == GEOMETRY_CHUNK_ID)
    {
        return Err("the archive holds no runtime form".to_owned());
    }
    let mine = fetch_runtime_form(s.container.source().as_ref(), id)
        .map_err(|e| format!("container: {e}"))?;
    Ok(compare(&mine, &retail))
}

fn parts(source: &dyn AssetSource, id: u32) -> String {
    super::AgentModel::load(source, &super::AgentKind::Npc { model_file_id: id })
        .map_or_else(|e| format!("{e}"), |m| m.len().to_string())
}

/// The container's download form of `270415` and of the player skeleton
/// `15018`, expanded by Eden, equals the runtime form both retail archives
/// store — every byte outside the key blocks, and the key blocks to the last
/// float bits — and `270415` decodes to the same parts.
#[test]
#[ignore = "requires Eden's container and a real Gw.dat"]
fn container_expansion_matches_the_archive_runtime_form() {
    let Some(mut s) = open() else {
        return;
    };
    for id in [DEFECT_MODEL, PLAYER_SKELETON] {
        let v = verdict(&mut s, id).expect("both sides serve it");
        println!("{id}: {v:?}");
        assert!(v.passes(), "{id}: {v:?}");
        assert_eq!(v.sequences.0, v.sequences.1, "{id}: sequence counts");
    }
    let container = parts(s.container.source().as_ref(), DEFECT_MODEL);
    let archive = parts(&s.game_dat, DEFECT_MODEL);
    println!("270415 parts: container {container}, archive {archive}");
    assert_eq!(container, archive, "270415 decodes to the same parts");
}

/// The survey: every character skeleton file the pregame cards reach, the
/// synthetic set, and the first `EDEN_SURVEY_LIMIT` (default 400) skinned
/// models of the archive's directory — each expanded from the container and
/// compared with the archive's runtime form. `EDEN_SURVEY_ALL=1` takes every
/// file with a `0x0FA1` instead, skeleton-only files included.
#[test]
#[ignore = "requires Eden's container and a real Gw.dat"]
fn expansion_survey() {
    let Some(mut s) = open() else {
        return;
    };
    let limit: usize = std::env::var("EDEN_SURVEY_LIMIT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(400);
    let all_animated = std::env::var("EDEN_SURVEY_ALL").is_ok_and(|v| v == "1");
    let mut ids: Vec<u32> = CHARACTER_SKELETONS.to_vec();
    ids.extend(super::synthetic::DEFAULT_NPC_MODELS);
    let mut slots = std::collections::BTreeSet::new();
    let directory: Vec<u32> = s
        .archive
        .directory_records()
        .filter(|r| slots.insert(r.mft_index))
        .map(|r| r.file_id)
        .collect();
    let mut skinned = 0usize;
    for id in directory {
        if skinned >= limit {
            break;
        }
        let Ok(bytes) = s.archive.read_plain(id) else {
            continue;
        };
        let chunks = chunk_list(&bytes);
        let skeleton = chunks.iter().any(|(i, _)| *i == SKELETON_CHUNK_ID);
        let geometry = chunks.iter().any(|(i, _)| *i == GEOMETRY_CHUNK_ID);
        if skeleton && (geometry || all_animated) {
            ids.push(id);
            skinned += 1;
        }
    }
    let (mut pass, mut fail, mut skipped) = (0usize, Vec::new(), BTreeMap::<String, usize>::new());
    let (mut identical, mut keys_only, mut max_abs_e9, mut merged) = (0usize, 0usize, 0u64, 0usize);
    let mut sections = BTreeMap::<&str, usize>::new();
    for id in ids {
        match verdict(&mut s, id) {
            Ok(v) => {
                if v.sequences.1 > v.sequences.0 || v.other.contains(&ADDITIONAL_FILES_CHUNK_ID) {
                    println!("  {id}: sequences {:?} other {:x?}", v.sequences, v.other);
                }
                match &v.fa1 {
                    Some(Fa1Diff::Identical) => identical += 1,
                    Some(Fa1Diff::KeyUlps { max_abs_e9: m, .. }) => {
                        keys_only += 1;
                        max_abs_e9 = max_abs_e9.max(*m);
                    }
                    _ => {}
                }
                if v.sequences.0 != 0
                    && chunk_list(&s.archive.read_plain(id).unwrap_or_default())
                        .iter()
                        .any(|(i, _)| *i == ADDITIONAL_FILES_CHUNK_ID)
                {
                    merged += 1;
                }
                for (at, name) in SURVEY_SECTIONS {
                    if v.stamps.get(at).is_some_and(|&b| b != 0) {
                        *sections.entry(name).or_default() += 1;
                    }
                }
                if v.passes() && v.sequences.0 == v.sequences.1 {
                    pass += 1;
                } else {
                    fail.push((id, v));
                }
            }
            Err(reason) => *skipped.entry(reason).or_default() += 1,
        }
    }
    println!(
        "survey: {pass} pass, {} fail; 0x0FA1 identical {identical}, key-float-only {keys_only} \
         (max |d| {max_abs_e9}e-9); with additional files {merged}; skipped {skipped:?}; \
         carrying {sections:?}",
        fail.len()
    );
    for (id, v) in fail.iter().take(40) {
        println!("  FAIL {id}: {v:?}");
    }
    assert!(fail.is_empty(), "{} files differ", fail.len());
}

/// Diagnostic dump: every stream of each `EDEN_FORMS_IDS` file (default
/// `270415,15018`) in the archive, the container's copy, and Eden's
/// expansion of it.
#[test]
#[ignore = "requires Eden's container and a real Gw.dat"]
fn forms_dump() {
    let ids: Vec<u32> = std::env::var("EDEN_FORMS_IDS").ok().map_or_else(
        || vec![DEFECT_MODEL, PLAYER_SKELETON],
        |v| v.split(',').filter_map(|s| s.trim().parse().ok()).collect(),
    );
    let Some(mut s) = open() else {
        return;
    };
    for id in ids {
        println!("== {id}");
        let served = block_on(
            s.container
                .source()
                .fetch(FetchRequest::one_off(AssetId::from_raw(u64::from(id)))),
        );
        match &served {
            Ok(asset) => show("container", &asset.bytes),
            Err(e) => println!("    container: {e}"),
        }
        for stream in 0..16_u16 {
            if let Ok(bytes) = s.archive.read_plain_stream(id, stream) {
                show(&format!("gw.dat stream {stream}"), &bytes);
            }
        }
        if let Ok(form) = fetch_runtime_form(s.container.source().as_ref(), id) {
            show("eden expansion", &form);
        }
        match verdict(&mut s, id) {
            Ok(v) => println!("    verdict: {v:?}"),
            Err(e) => println!("    verdict: {e}"),
        }
    }
}

/// **Each survey skeleton is a skeleton file in the archive**: its head stream
/// carries a skeleton chunk that parses, with sequences. Needs `EDEN_GAME_DAT`
/// only. Fails on a mistyped id, or one that names a model or a texture.
#[test]
#[ignore = "requires a real Gw.dat"]
fn character_skeletons_are_skeleton_files() {
    let Some(mut archive) = std::env::var_os("EDEN_GAME_DAT").and_then(|path| {
        eden_container::legacy::LegacyArchive::open_path(std::path::Path::new(&path)).ok()
    }) else {
        crate::retail_dat::skip("EDEN_GAME_DAT is unset or will not open");
        return;
    };
    let mut not_skeletons = Vec::new();
    for id in CHARACTER_SKELETONS {
        let sequences = archive.read_plain(id).ok().and_then(|bytes| {
            chunk_list(&bytes)
                .into_iter()
                .find(|(chunk, _)| *chunk == SKELETON_CHUNK_ID)
                .and_then(|(_, payload)| Skeleton::parse(&payload).ok().map(|s| s.sequence_count()))
        });
        match sequences {
            Some(n) if n > 0 => println!("{id}: {n} sequences"),
            _ => not_skeletons.push(id),
        }
    }
    assert!(
        not_skeletons.is_empty(),
        "not skeleton files: {not_skeletons:?}"
    );
}
