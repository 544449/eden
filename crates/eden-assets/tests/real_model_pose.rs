//! The pose evaluator against **real retail bytes**.
//!
//! Nothing in the archive records the matrices a pose should give, so this sweep
//! cannot check the *values*. It checks what they are built from:
//!
//! 1. **Every retail skeleton composes**, over the whole archive, with every
//!    matrix element finite at three separate ticks — the earliest key time,
//!    the midpoint and the latest. `Pose::rest` alone takes the clamp branch on
//!    every track, so without the tick sweep the interpolating path would never
//!    run against a real key. Some skeletons repeat a key time; that is benign.
//!
//! 2. **A bind-pose skeleton poses to exact identities.** It is the property
//!    every static placed object rests on, and a broken pivot sandwich shows up
//!    here as a translation on every model with a non-zero pivot.
//!
//! 3. **`TransformId` indexes the COMPACTED palette, not the transform
//!    array** — the two differ only on models that set bit 28. The test
//!    resolves every geoset group's ids against the palette and counts how many
//!    fall between `palette_len` and `transform_count`; that must be zero. It
//!    also requires ids on the very last compacted slot
//!    (`ids_on_the_last_slot`), so that the zero means something.
//!
//! # The sweep covers the whole archive
//!
//! It walks every record rather than a sample, and the summary prints the
//! spread: the distinct transform counts, the flag words above the hierarchy
//! byte, both hierarchy encodings, and the bind-pose/keyed split.
//! `EDEN_POSE_LIMIT=<n>` exists for a quick pass.
//!
//! # Why this file may name `eden-container` and `eden-compress`
//!
//! They are **`[dev-dependencies]`** of `eden-assets`, which
//! the crate-boundary check exempts from the edge table by design. **A test
//! may reach the archive; the parser may not.** Same reasoning, and the same
//! wording, as `tests/real_model_skeleton.rs`.
//!
//! # No payload is committed
//!
//! Everything asserted below is a count or a structural property of a fixed
//! retail archive, never a hash of the publisher content. The archive is opened
//! **read-only** and never written to.
//!
//! # Running it
//!
//! ```text
//! EDEN_GAME_DAT=<path to a copy of the archive> \
//!   cargo test -p eden-assets --test all -- real_model_pose:: --ignored --nocapture
//! ```
//!
//! `#[ignore]`d because it needs the 4.2 GB retail archive. **The skip path
//! is not ignored** and runs everywhere — the branch that executes on every
//! machine without the archive is the one most likely to rot unnoticed.

use std::collections::BTreeMap;
use std::fs::File;

use eden_assets::map::MapChunks;
use eden_assets::model::pose::Pose;
use eden_assets::model::{
    Geoset, PoseMatrix, SKELETON_CHUNK_ID, Skeleton, TransformId, locate_geoset_array,
};
use eden_container::legacy::LegacyArchive;
use eden_core::SourceKey;

use crate::common::{announce_skip, ffna_type, leading_u32, plaintext, skip_reason};

/// The FFNA container type bytes that mark a **model**.
const FFNA_TYPES_MODEL: [u8; 2] = [0x02, 0x08];

const GEOMETRY_CHUNK_ID: u32 = 0x0000_0FA0;
const STRING_TABLE_CHUNK_ID: u32 = 0x0000_0FA5;

/// What the sweep found. Every field is a count; none is content.
#[derive(Default, Debug)]
struct Census {
    records: usize,
    models: usize,
    with_skeleton: usize,

    /// Skeletons `Skeleton::parse` accepted; a parse failure is counted and
    /// skipped.
    parsed: usize,
    /// Poses composed. Every parsed skeleton must reach this.
    posed: usize,
    /// `Pose::rest` refusals, by error discriminant. Expected empty.
    pose_errors: BTreeMap<String, usize>,

    /// Skeletons whose palette length disagreed with `Skeleton::palette_len`.
    palette_len_mismatch: usize,
    /// Skeletons whose world array was not one matrix per transform.
    world_len_mismatch: usize,
    /// Matrices carrying a non-finite element, at any of the three ticks.
    non_finite: usize,

    // ---- the bind-pose prediction ----------------------------------------
    /// `Skeleton::is_bind_pose()` skeletons, i.e. no transform has a key.
    bind_pose: usize,
    /// ... of those, the ones whose whole palette is **exactly** the identity.
    bind_pose_exact_identity: usize,
    /// ... and whose palette is within `1e-6` but not exact.
    bind_pose_near_identity: usize,
    /// Bind-pose skeletons that carry at least one non-zero pivot, without which
    /// the identity check cannot fail.
    bind_pose_with_nonzero_pivot: usize,

    // ---- the TransformId / palette join ----------------------------------
    /// Models carrying both a `0x0FA0` and a `0x0FA1` chunk.
    with_both_chunks: usize,
    /// ... of those, the ones whose geoset array could be located and walked.
    joined: usize,
    /// Distinct `(model, geoset, group)` transform ids resolved.
    ids_seen: usize,
    /// Ids that named a palette slot. Must equal `ids_seen`.
    ids_in_palette: usize,
    /// Ids at or past `palette_len` but inside `transform_count`, i.e. ids that
    /// would resolve against the raw transform array and not against the
    /// compacted palette. Must be zero.
    ids_in_the_compaction_gap: usize,
    /// Ids past the transform count entirely: neither reading resolves them.
    ids_past_everything: usize,
    /// Ids landing exactly on `palette_len - 1`; must be non-zero, so that a zero
    /// in `ids_in_the_compaction_gap` means something.
    ids_on_the_last_slot: usize,
    /// Ids inside `Skeleton::palette_len` that `Pose::matrix` still refused: the
    /// evaluator's own palette being short.
    ids_pose_shorter_than_skeleton: usize,
    /// Models whose highest id is exactly `palette_len - 1` **and** which set
    /// bit 28 somewhere.
    tight_fit_with_compaction: usize,
    /// Models that set bit 28 somewhere and carry geometry at all -- the
    /// denominator for the line above.
    joined_with_compaction: usize,

    // ---- spread ----------------------------------------------------------
    /// Transform counts and how many skeletons had each.
    transform_counts: BTreeMap<u32, usize>,
    /// Flag bits above the hierarchy byte, unioned over every transform.
    flag_words: BTreeMap<u32, usize>,
    composited: usize,
    non_composited: usize,
    /// Skeletons with at least one billboard transform, and the two counters
    /// `Pose` reports for them.
    with_billboards: usize,
    billboard_slots_total: usize,
    billboard_transforms_total: usize,
    /// Billboard transforms that are also ancestor-only, so they have no slot
    /// to substitute into. `pose.rs` documents this case.
    billboards_without_a_slot: usize,
}

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
// One long function on purpose: it is a linear script -- open, sweep,
// decompress, filter, parse, pose, report -- and the order of the steps is the
// thing a reader wants to see. Same reasoning, and the same allow, as
// tests/real_model_skeleton.rs.
#[allow(clippy::too_many_lines)]
fn every_real_model_poses() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return;
    };
    let file = match File::open(&path) {
        Ok(f) => f,
        Err(e) => {
            if let Some(reason) = skip_reason(&path, &e) {
                announce_skip(&reason);
                return;
            }
            panic!("open {}: {e}", path.display());
        }
    };
    let mut archive = LegacyArchive::open(file).expect("parse Gw.dat header/mft/directory");

    // **not** `SourceKey::archive_stream1`.
    let ids: Vec<(u32, u16)> = archive
        .directory_records()
        .filter_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| (r.file_id, u16::from(e.stream_index)))
        })
        .collect();

    let limit: usize = std::env::var("EDEN_POSE_LIMIT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(usize::MAX);

    let mut c = Census {
        records: ids.len(),
        ..Census::default()
    };

    for (file_id, stream) in ids {
        if c.models >= limit {
            break;
        }
        let Ok(raw) = archive.read_raw(SourceKey::Archive { file_id, stream }) else {
            continue;
        };
        let Some(plain) = plaintext(raw) else {
            continue;
        };
        let Some(kind) = ffna_type(&plain) else {
            continue;
        };
        if !FFNA_TYPES_MODEL.contains(&kind) {
            continue;
        }
        c.models = c.models.saturating_add(1);

        let Ok(chunks) = MapChunks::parse(&plain) else {
            continue;
        };

        let mut skeleton_chunk = None;
        let mut geometry_chunk = None;
        let mut strings = None;
        for chunk in chunks.iter() {
            match chunk.id.raw() {
                SKELETON_CHUNK_ID => skeleton_chunk = Some(chunk),
                GEOMETRY_CHUNK_ID => geometry_chunk = Some(chunk),
                STRING_TABLE_CHUNK_ID => strings = Some(chunk),
                _ => {}
            }
        }
        let Some(skeleton_chunk) = skeleton_chunk else {
            continue;
        };
        c.with_skeleton = c.with_skeleton.saturating_add(1);

        let Ok(skeleton) = Skeleton::parse(skeleton_chunk.bytes) else {
            continue;
        };
        c.parsed = c.parsed.saturating_add(1);
        record_spread(&mut c, &skeleton);

        let pose = match Pose::rest(&skeleton) {
            Ok(p) => {
                c.posed = c.posed.saturating_add(1);
                p
            }
            Err(e) => {
                bump(&mut c.pose_errors, discriminant(&e));
                continue;
            }
        };

        if pose.palette().len() != skeleton.palette_len() as usize {
            c.palette_len_mismatch = c.palette_len_mismatch.saturating_add(1);
        }
        if pose.world_matrices().len() != skeleton.transforms().len() {
            c.world_len_mismatch = c.world_len_mismatch.saturating_add(1);
        }
        if !all_finite(&pose) {
            c.non_finite = c.non_finite.saturating_add(1);
        }

        // The interpolator, on real tracks. `rest` takes the early-out branch
        // and would never reach a weight computation, so a NaN from a repeated
        // key time is invisible without these.
        let span = key_time_span(&skeleton);
        for tick in [span.0, midpoint(span), span.1] {
            if let Ok(p) = Pose::at_tick(&skeleton, tick)
                && !all_finite(&p)
            {
                c.non_finite = c.non_finite.saturating_add(1);
            }
        }

        record_bind_pose(&mut c, &skeleton, &pose);
        record_billboards(&mut c, &skeleton, &pose);

        // ---- the join, and it needs both chunks -------------------------
        let Some(geometry_chunk) = geometry_chunk else {
            continue;
        };
        c.with_both_chunks = c.with_both_chunks.saturating_add(1);
        let texture_names = strings.map_or(0, |s| leading_u32(s.bytes).unwrap_or(0));
        let Ok(found) = locate_geoset_array(geometry_chunk.bytes, texture_names) else {
            continue;
        };
        let Ok(walker) = found.geosets() else {
            continue;
        };
        let mut highest: Option<u32> = None;
        let mut geosets_ok = true;
        for next in walker {
            let Ok(g) = next else {
                geosets_ok = false;
                break;
            };
            record_ids(&mut c, &skeleton, &pose, &g, &mut highest);
        }
        if !geosets_ok {
            continue;
        }
        c.joined = c.joined.saturating_add(1);
        if skeleton.ancestor_only_count() > 0 {
            c.joined_with_compaction = c.joined_with_compaction.saturating_add(1);
            if highest.is_some_and(|h| h.saturating_add(1) == skeleton.palette_len()) {
                c.tight_fit_with_compaction = c.tight_fit_with_compaction.saturating_add(1);
            }
        }
    }

    print_census(&c);

    // ---- assertions: counts and structure, never content -----------------
    //
    // Bounds rather than equalities where the archive's own size is the
    // quantity: it is patched periodically and an exact count would go red for
    // the wrong reason. Everything that must be *zero* is asserted as zero.

    assert!(
        c.models > 0,
        "no FFNA model container (types {FFNA_TYPES_MODEL:?}) in {} records; \
         the sweep is in the wrong place, not the evaluator",
        c.records
    );
    assert!(
        c.with_skeleton > 20_000,
        "only {} models carried a {SKELETON_CHUNK_ID:#x} chunk (real_model_skeleton.rs \
         full archive: 23,435 of 62,112)",
        c.with_skeleton
    );
    assert_eq!(
        c.pose_errors.len(),
        0,
        "a retail skeleton parsed and then failed to pose: {:?}",
        c.pose_errors
    );
    assert_eq!(c.posed, c.parsed, "every parsed skeleton must compose");
    assert_eq!(
        c.palette_len_mismatch, 0,
        "Pose::palette disagreed with Skeleton::palette_len on {} skeletons",
        c.palette_len_mismatch
    );
    assert_eq!(
        c.world_len_mismatch, 0,
        "Pose::world_matrices was not one matrix per transform on {} skeletons",
        c.world_len_mismatch
    );
    assert_eq!(
        c.non_finite, 0,
        "{} poses carried a non-finite matrix element; the likeliest cause is a \
         zero-span key-time weight, which 204 retail skeletons can produce",
        c.non_finite
    );

    // Bind-pose skeletons pose to identities.
    assert!(
        c.bind_pose_with_nonzero_pivot > 0,
        "no bind-pose skeleton has a non-zero pivot, so the check below would check nothing"
    );
    assert_eq!(
        c.bind_pose_exact_identity,
        c.bind_pose,
        "{} of {} bind-pose skeletons did not compose to exact identities \
         ({} were within 1e-6); every one is expected to",
        c.bind_pose.saturating_sub(c.bind_pose_exact_identity),
        c.bind_pose,
        c.bind_pose_near_identity
    );

    // The join.
    assert!(
        c.joined_with_compaction > 0,
        "no model has a skeleton that sets bit 28, so the check below would check nothing"
    );
    assert_eq!(
        c.ids_in_the_compaction_gap, 0,
        "{} geoset transform ids are in the raw transform array but not in the compacted palette",
        c.ids_in_the_compaction_gap
    );
    assert_eq!(
        c.ids_past_everything, 0,
        "{} geoset transform ids named no transform at all under either reading",
        c.ids_past_everything
    );
    assert_eq!(
        c.ids_pose_shorter_than_skeleton, 0,
        "{} ids were inside Skeleton::palette_len and still unresolvable; the          evaluator's palette is short, which is our defect and not the format's",
        c.ids_pose_shorter_than_skeleton
    );
    assert_eq!(c.ids_in_palette, c.ids_seen, "every id must name a slot");
    assert!(
        c.ids_on_the_last_slot > 0,
        "no transform id is the last compacted slot, so a palette one entry too long would \
            not be noticed"
    );
    assert!(
        c.tight_fit_with_compaction > 0,
        "no model with bit-28 transforms used its highest palette slot, so a \
         palette one entry too long would have passed every check above"
    );

    // Spread.
    assert!(
        c.transform_counts.len() > 20,
        "only {} distinct transform counts; the sweep is sampling, not covering",
        c.transform_counts.len()
    );
    assert!(
        c.composited > 0 && c.non_composited > 0,
        "both hierarchy encodings must be exercised: {} composited, {} not",
        c.composited,
        c.non_composited
    );
    assert!(
        c.bind_pose > 0 && c.parsed > c.bind_pose,
        "both the keyless and the keyed path must be exercised: {} of {} are \
         bind-pose",
        c.bind_pose,
        c.parsed
    );
}

fn record_spread(c: &mut Census, s: &Skeleton<'_>) {
    let count = u32::try_from(s.transforms().len()).unwrap_or(u32::MAX);
    bump(&mut c.transform_counts, count);
    let mut flags = 0u32;
    for t in s.transforms() {
        flags |= t.flags() & !0xFF;
    }
    bump(&mut c.flag_words, flags);
    if s.is_composited() {
        c.composited = c.composited.saturating_add(1);
    } else {
        c.non_composited = c.non_composited.saturating_add(1);
    }
}

fn record_bind_pose(c: &mut Census, s: &Skeleton<'_>, pose: &Pose) {
    if !s.is_bind_pose() {
        return;
    }
    c.bind_pose = c.bind_pose.saturating_add(1);
    if s.transforms()
        .iter()
        .any(|t| t.rest().iter().any(|v| *v != 0.0))
    {
        c.bind_pose_with_nonzero_pivot = c.bind_pose_with_nonzero_pivot.saturating_add(1);
    }
    let exact = pose.palette().iter().all(|m| *m == PoseMatrix::IDENTITY);
    if exact {
        c.bind_pose_exact_identity = c.bind_pose_exact_identity.saturating_add(1);
    } else if pose.palette().iter().all(near_identity) {
        c.bind_pose_near_identity = c.bind_pose_near_identity.saturating_add(1);
    }
}

fn record_billboards(c: &mut Census, s: &Skeleton<'_>, pose: &Pose) {
    if pose.billboard_count() == 0 {
        return;
    }
    c.with_billboards = c.with_billboards.saturating_add(1);
    c.billboard_slots_total = c
        .billboard_slots_total
        .saturating_add(pose.billboard_slots().len());
    c.billboard_transforms_total = c
        .billboard_transforms_total
        .saturating_add(pose.billboard_count());
    let without = pose
        .billboard_count()
        .saturating_sub(pose.billboard_slots().len());
    c.billboards_without_a_slot = c.billboards_without_a_slot.saturating_add(without);
    let _ = s;
}

/// Resolves one geoset's transform ids against the pose, and buckets each by
/// which reading of `TransformId` would have accepted it.
fn record_ids(
    c: &mut Census,
    s: &Skeleton<'_>,
    pose: &Pose,
    g: &Geoset<'_>,
    highest: &mut Option<u32>,
) {
    let transforms = u32::try_from(s.transforms().len()).unwrap_or(u32::MAX);
    let palette = s.palette_len();
    for id in g.groups().transform_ids() {
        c.ids_seen = c.ids_seen.saturating_add(1);
        *highest = Some(highest.map_or(id.0, |h| h.max(id.0)));

        // Decided by the skeleton's own two counts, so a defect in `Pose` cannot
        // move it.
        if id.0 >= transforms {
            c.ids_past_everything = c.ids_past_everything.saturating_add(1);
        } else if id.0 >= palette {
            c.ids_in_the_compaction_gap = c.ids_in_the_compaction_gap.saturating_add(1);
        } else if id.0.saturating_add(1) == palette {
            // An id on the very last compacted slot.
            c.ids_on_the_last_slot = c.ids_on_the_last_slot.saturating_add(1);
        }

        // And, separately, the evaluator must agree with that reading.
        if pose.matrix(TransformId(id.0)).is_some() {
            c.ids_in_palette = c.ids_in_palette.saturating_add(1);
        } else if id.0 < palette {
            c.ids_pose_shorter_than_skeleton = c.ids_pose_shorter_than_skeleton.saturating_add(1);
        }
    }
}

/// The earliest and latest key time in a skeleton, or `(0, 0)` when it has no
/// keys at all.
fn key_time_span(s: &Skeleton<'_>) -> (i32, i32) {
    let mut lo = i32::MAX;
    let mut hi = i32::MIN;
    for t in s.transforms() {
        for time in t
            .position()
            .times()
            .chain(t.rotation().times())
            .chain(t.scale().times())
        {
            lo = lo.min(time);
            hi = hi.max(time);
        }
    }
    if lo > hi { (0, 0) } else { (lo, hi) }
}

/// The midpoint of a tick span. `i32::midpoint` rather than `(lo + hi) / 2`
/// because the span can legitimately straddle the whole `i32` range.
fn midpoint((lo, hi): (i32, i32)) -> i32 {
    i32::midpoint(lo, hi)
}

fn all_finite(pose: &Pose) -> bool {
    pose.world_matrices()
        .iter()
        .chain(pose.palette())
        .all(|m| m.rows.iter().flatten().all(|v| v.is_finite()))
}

fn near_identity(m: &PoseMatrix) -> bool {
    let i = PoseMatrix::IDENTITY;
    m.rows
        .iter()
        .flatten()
        .zip(i.rows.iter().flatten())
        .all(|(a, b)| (a - b).abs() < 1e-6)
}

/// The `Debug` discriminant only: the numbers would make every distinct
/// failure its own bucket and hide the shape.
fn discriminant<E: std::fmt::Debug>(e: &E) -> String {
    format!("{e:?}")
        .split_once(' ')
        .map_or_else(|| format!("{e:?}"), |(head, _)| head.to_owned())
}

fn bump<K: Ord>(map: &mut BTreeMap<K, usize>, key: K) {
    *map.entry(key).or_insert(0) = map.get(&key).copied().unwrap_or(0).saturating_add(1);
}

fn print_census(c: &Census) {
    println!("\n-- pose sweep -----------------------------------------------");
    println!("  directory records:       {}", c.records);
    println!("  FFNA models:             {}", c.models);
    println!("  with a 0x0FA1 chunk:     {}", c.with_skeleton);
    println!("  skeletons parsed:        {}", c.parsed);
    println!("  poses composed:          {}", c.posed);
    println!("  pose errors:             {:?}", c.pose_errors);
    println!("  palette length mismatch: {}", c.palette_len_mismatch);
    println!("  world length mismatch:   {}", c.world_len_mismatch);
    println!("  non-finite matrices:     {}", c.non_finite);
    println!("\n  bind pose (no keys):     {}", c.bind_pose);
    println!("    exactly identity:      {}", c.bind_pose_exact_identity);
    println!("    near but not exact:    {}", c.bind_pose_near_identity);
    println!(
        "    with a non-zero pivot: {}",
        c.bind_pose_with_nonzero_pivot
    );
    println!("\n  models with both chunks: {}", c.with_both_chunks);
    println!("    geometry also walked:  {}", c.joined);
    println!("    transform ids seen:    {}", c.ids_seen);
    println!("    resolved in palette:   {}", c.ids_in_palette);
    println!("    IN THE COMPACTION GAP: {}", c.ids_in_the_compaction_gap);
    println!("    on the last slot (ctrl): {}", c.ids_on_the_last_slot);
    println!(
        "    pose palette too short: {}",
        c.ids_pose_shorter_than_skeleton
    );
    println!("    past everything:       {}", c.ids_past_everything);
    println!(
        "    tight fit / bit-28:    {} of {}",
        c.tight_fit_with_compaction, c.joined_with_compaction
    );
    println!(
        "\n  composited / not:        {} / {}",
        c.composited, c.non_composited
    );
    println!("  distinct bone counts:    {}", c.transform_counts.len());
    println!("  distinct flag words:     {}", c.flag_words.len());
    println!(
        "  bone counts (top 12):    {}",
        head(&c.transform_counts, 12)
    );
    println!("  flag words:              {}", head_hex(&c.flag_words, 16));
    println!("\n  skeletons w/ billboards: {}", c.with_billboards);
    println!(
        "    billboard transforms:  {}",
        c.billboard_transforms_total
    );
    println!("    of which have a slot:  {}", c.billboard_slots_total);
    println!(
        "    ancestor-only (no slot): {}",
        c.billboards_without_a_slot
    );
    println!("-------------------------------------------------------------\n");
}

fn head(map: &BTreeMap<u32, usize>, n: usize) -> String {
    let mut rows: Vec<(u32, usize)> = map.iter().map(|(k, v)| (*k, *v)).collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.1));
    rows.truncate(n);
    rows.iter()
        .map(|(k, v)| format!("{k}x{v}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn head_hex(map: &BTreeMap<u32, usize>, n: usize) -> String {
    let mut rows: Vec<(u32, usize)> = map.iter().map(|(k, v)| (*k, *v)).collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.1));
    rows.truncate(n);
    rows.iter()
        .map(|(k, v)| format!("{k:#010x}x{v}"))
        .collect::<Vec<_>>()
        .join(" ")
}
