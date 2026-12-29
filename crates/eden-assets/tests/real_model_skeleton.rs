//! The FFNA **skeleton** chunk against **real retail bytes**.
//!
//! This test checks `eden_assets::model::skeleton`: it sweeps the retail
//! archive, decompresses every live stream, keeps the FFNA **model**
//! containers, and parses every `0x0FA1` chunk in them.
//!
//! # What this covers that a synthetic test cannot
//!
//! 1. **The payload is a pure sequential walk with no offset table**, so a wrong
//!    size term anywhere silently relocates every table after it.
//!    `Skeleton::payload_end` reports where the walk landed, and it must land
//!    **exactly** on the end of the chunk across the whole archive.
//!
//! 2. **The keyframe blob's size formula `n1*20 + (n0+n2)*16` is blind to the
//!    track order**, so a wrong order only shows one table later, which is (1).
//!
//! 3. **The hierarchy byte** — the low byte of a transform's flags word — is
//!    either a 1-based `parentId` or a `popCount`. Both readings are evaluated
//!    on every skeleton in the archive.
//!
//! # Why this file may name `eden-container` and `eden-compress`
//!
//! They are **`[dev-dependencies]`** of `eden-assets`, which
//! the crate-boundary check exempts from the edge table by design. **A
//! test may reach the archive; the parser may not.** Same reasoning, and the
//! same wording, as `tests/real_model_geometry.rs`.
//!
//! # No payload is committed
//!
//! Everything asserted below is a **count or a structural property** of a
//! fixed retail archive, never a hash of the publisher content. The archive is
//! opened **read-only** and never written to.
//!
//! # Running it
//!
//! ```text
//! cargo test -p eden-assets --test all -- real_model_skeleton:: --ignored --nocapture
//! ```
//!
//! `EDEN_SKELETON_LIMIT=<n>` stops after `n` model containers, for a quick
//! pass.
//!
//! `#[ignore]`d because it needs the 4.2 GB retail archive. **The skip path
//! is not ignored** and runs everywhere — the branch that executes on every
//! machine without the archive is the one most likely to rot unnoticed.

use std::collections::BTreeMap;
use std::fs::File;

use eden_assets::map::MapChunks;
use eden_assets::model::{
    PayloadEnd, SKELETON_CHUNK_ID, SOURCE_SKELETON_CHUNK_ID, Skeleton, Transform,
};
use eden_container::legacy::{Compression, LegacyArchive, RawStream};
use eden_core::SourceKey;

use crate::common::{MAX_PLAIN, announce_skip, ffna_type, skip_reason};

/// The FFNA container type bytes that mark a **model**, from
/// the archive census. Identical to the geometry sweep's.
const FFNA_TYPES_MODEL: [u8; 2] = [0x02, 0x08];

/// Every transform flag bit above the hierarchy byte that the client reads.
const DOCUMENTED_FLAG_BITS: u32 = 0x0000_1F00 // 8..12, action-point count
    | 0x0400_0000 // 26, attached light
    | 0x1000_0000 // 28, ancestor only
    | 0x2000_0000 // 29, fixed transform
    | 0xC000_0000; // 30/31, billboard

/// What the sweep found. Every field is a count; none is content.
#[derive(Default, Debug)]
struct Census {
    records: usize,
    read_failed: usize,
    decompress_failed: usize,
    too_large: usize,
    ffna: usize,
    models: usize,
    model_walk_failed: usize,

    /// **The two chunk families.** A model may carry the
    /// runtime `0x0FA1`, the source `0x0BB9`, or neither. Counting them
    /// separately is what makes the discrimination a measurement instead of
    /// a warning in a comment.
    with_runtime_chunk: usize,
    with_source_chunk: usize,
    with_both_chunks: usize,
    with_neither_chunk: usize,

    parsed: usize,
    /// Every distinct parse error, by its `Debug` discriminant.
    parse_errors: BTreeMap<String, usize>,

    /// Where the payload walk ended, by kind.
    payload_end: BTreeMap<&'static str, usize>,
    /// Distinct trailing-remainder sizes, when the walk landed short.
    trailing_sizes: BTreeMap<usize, usize>,

    /// The action-point records. The record reads as `{u32 id; f32 pos[3]}` at
    /// stride `0x18`; the meaning of the trailing 8 bytes is not known.
    action_points: usize,
    /// Records whose trailing eight bytes are all zero.
    tail_all_zero: usize,
    /// The distinct non-zero tails, so a constant or a small enum is visible.
    tails: BTreeMap<[u8; 8], usize>,
    /// The distinct action-point ids.
    point_ids: BTreeMap<u32, usize>,
    /// Which table stopped the walk, when one did.
    unsized_tables: BTreeMap<String, usize>,
    /// Skeletons declaring **none** of the tables the walk cannot size.
    eligible_for_exact: usize,

    bones: u64,
    /// Bone counts, and how many skeletons carried each.
    bone_counts: BTreeMap<u32, usize>,
    /// Skeletons where **no** transform carries a keyframe — the bind-pose
    /// case that needs no evaluation at all.
    bind_pose: usize,
    /// Skeletons the file marks composited (`hdr+0x08` bit 0).
    composited: usize,

    /// Total keys by track, so "the blob walk was exercised" is a number.
    position_keys: u64,
    rotation_keys: u64,
    scale_keys: u64,
    /// Transforms carrying at least one key of each kind.
    with_position: usize,
    with_rotation: usize,
    with_scale: usize,
    /// Key-time monotonicity, checked over every key of every track.
    key_times_ok: usize,
    key_times_failed: usize,

    /// Transforms with bit 28 set, and the skeletons carrying one.
    ancestor_only: u64,
    skeletons_with_ancestor_only: usize,
    /// Other flag bits, counted because they cost nothing.
    billboard: u64,
    with_light: u64,
    /// Every distinct value of `flags >> 8`, so an unrecorded bit is visible.
    flag_bits_seen: u32,

    // ---- The hierarchy byte, the whole point of the sweep ---------------
    /// Skeletons whose hierarchy bytes all read as 1-based parent indices.
    parent_tree_ok: usize,
    parent_tree_failed: usize,
    /// Skeletons whose hierarchy bytes read as a valid pop-count walk.
    pop_counts_ok: usize,
    pop_counts_failed: usize,
    /// Skeletons where **both** readings are consistent — the ambiguous
    /// case, which single-bone skeletons produce trivially.
    both_readings_ok: usize,
    /// Skeletons with more than one bone, where the two readings actually
    /// have room to disagree.
    multi_bone: usize,
    multi_bone_parent_ok: usize,
    multi_bone_pop_ok: usize,
    /// Of the skeletons the pop-count reading fails on, how many the file marks
    /// composited. A composited skeleton's byte holds a parent id.
    pop_failed_composited: usize,
    pop_failed_plain: usize,
    /// Multi-bone skeletons the file does **not** mark composited.
    plain_multi_bone: usize,
    /// Of those, how many read as a valid pop-count walk whose depth also ends
    /// exactly on `hdr+0x30`.
    plain_multi_bone_pop_exact: usize,
    /// Keyframe times that repeat versus times that go backwards.
    equal_times: u64,
    decreasing_times: u64,
    /// Which encoding each skeleton's hierarchy bytes were read under.
    encodings: BTreeMap<String, usize>,
    /// Skeletons whose bytes resolved to a well-formed parent array.
    hierarchy_ok: usize,
    hierarchy_failed: usize,
    /// How many roots each hierarchy had.
    root_counts: BTreeMap<usize, usize>,
    /// Distinct hierarchy byte values, and how many transforms carried each.
    hierarchy_bytes: BTreeMap<u8, u64>,
    /// Final stack depths from `hdr+0x30`, and how many skeletons carried
    /// each. A parent-index file has no reason to populate this.
    final_depths: BTreeMap<u8, usize>,
}

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
// One long function on purpose: it is a linear script -- open, sweep,
// decompress, filter, parse, report -- and the order of the steps is the
// thing a reader wants to see. The same reasoning, and the same allow, as
// tests/real_model_geometry.rs.
#[allow(clippy::too_many_lines)]
fn every_real_model_skeleton_parses() {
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

    let limit: usize = std::env::var("EDEN_SKELETON_LIMIT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(usize::MAX);

    let mut census = Census {
        records: ids.len(),
        ..Census::default()
    };

    for (file_id, stream) in ids {
        if census.models >= limit {
            break;
        }
        let Ok(raw) = archive.read_raw(SourceKey::Archive { file_id, stream }) else {
            census.read_failed = census.read_failed.saturating_add(1);
            continue;
        };
        let Some(plain) = plaintext(raw, &mut census) else {
            continue;
        };
        let Some(kind) = ffna_type(&plain) else {
            continue;
        };
        census.ffna = census.ffna.saturating_add(1);
        if !FFNA_TYPES_MODEL.contains(&kind) {
            continue;
        }
        census.models = census.models.saturating_add(1);

        let Ok(chunks) = MapChunks::parse(&plain) else {
            census.model_walk_failed = census.model_walk_failed.saturating_add(1);
            continue;
        };

        // The family discrimination, made explicit: a `0x0BB9` chunk read
        // against the `0x0FA1` header map would parse without failing, so
        // the selector is the chunk id and never a heuristic.
        let mut runtime = None;
        let mut source = false;
        for c in chunks.iter() {
            match c.id.raw() {
                SKELETON_CHUNK_ID => runtime = Some(c),
                SOURCE_SKELETON_CHUNK_ID => source = true,
                _ => {}
            }
        }
        match (runtime.is_some(), source) {
            (true, true) => {
                census.with_both_chunks = census.with_both_chunks.saturating_add(1);
                census.with_runtime_chunk = census.with_runtime_chunk.saturating_add(1);
                census.with_source_chunk = census.with_source_chunk.saturating_add(1);
            }
            (true, false) => {
                census.with_runtime_chunk = census.with_runtime_chunk.saturating_add(1);
            }
            (false, true) => census.with_source_chunk = census.with_source_chunk.saturating_add(1),
            (false, false) => {
                census.with_neither_chunk = census.with_neither_chunk.saturating_add(1);
            }
        }
        let Some(chunk) = runtime else {
            continue;
        };

        let skeleton = match Skeleton::parse(chunk.bytes) {
            Ok(s) => {
                census.parsed = census.parsed.saturating_add(1);
                s
            }
            Err(e) => {
                bump(&mut census.parse_errors, discriminant(&e));
                continue;
            }
        };
        record_skeleton(&mut census, &skeleton);
    }

    print_census(&census);

    // ---- the assertions, all counts and structure, no content -------------
    //
    // Full-archive figures are named beside each lower bound. They are bounds
    // rather than equalities: the archive is patched periodically and an
    // exact count would fail for the wrong reason, but a large drop stays
    // visible.

    // ---- THE ACTION-POINT TABLE -----------------------------------------
    //
    // The full archive holds 37,979 records, 6,269 with an all-zero tail, 447
    // distinct non-zero tails, 15 distinct ids. The assertions are looser, so
    // that they survive a different archive.
    assert!(
        census.action_points > 10_000,
        "only {} action-point records in the archive (full archive: 37,979); the table          is decoded but is not being reached",
        census.action_points
    );
    // **The trailing eight bytes are DATA, not padding.** Their meaning is
    // unknown.
    assert!(
        census.tails.len() > 50,
        "only {} distinct non-zero tails over {} records -- few enough to be a          constant or a flag, which would change what the field can be",
        census.tails.len(),
        census.action_points
    );
    assert!(
        census.tail_all_zero < census.action_points,
        "every tail is zero, so the field is padding after all"
    );
    // **The id space is small**: the action-coordinate lookup matches on this
    // id, so it is an enum-like key rather than per-record data.
    assert!(
        census.point_ids.len() < 100,
        "{} distinct action-point ids over {} records -- an id that varies per          record is not something the action-point lookup could match on, so the field is          probably not the id",
        census.point_ids.len(),
        census.action_points
    );

    assert!(
        census.models > 0,
        "no FFNA model container (types {FFNA_TYPES_MODEL:?}) in {} records; \
         the sweep is in the wrong place, not the format",
        census.records
    );
    assert!(
        census.with_runtime_chunk > 20_000,
        "only {} models carried a {SKELETON_CHUNK_ID:#x} chunk (full archive: 23,435 of 62,112)",
        census.with_runtime_chunk
    );
    assert_eq!(
        census.parse_errors.len(),
        0,
        "a retail skeleton chunk failed to parse: {:?}",
        census.parse_errors
    );
    assert_eq!(
        census.parsed, census.with_runtime_chunk,
        "every located skeleton chunk must parse"
    );
    assert!(
        census.bones > 150_000,
        "only {} bones (full archive: 215,107); the sweep shrank",
        census.bones
    );
    assert_eq!(
        census.hierarchy_failed, 0,
        "a retail skeleton's hierarchy bytes did not resolve under the encoding \
         its composited flag selects"
    );
    assert_eq!(
        census.hierarchy_ok, census.parsed,
        "every parsed skeleton must yield a well-formed parent array"
    );

    // Retail repeats a key time and never goes backwards, so
    // **non-decreasing** is the real invariant; rejecting on a strict one would
    // discard models the game ships.
    assert_eq!(
        census.decreasing_times, 0,
        "a keyframe time went backwards; only repeats were expected \
         (here: {} repeats, 0 decreases)",
        census.equal_times
    );
    assert!(
        census.key_times_failed > 0,
        "no skeleton repeats a key time (the full archive has 204 of 23,435)"
    );

    // ---- the headline: the walk lands exactly where it can --------------
    //
    // `Exact` is only reachable for a skeleton that declares none of the tables
    // whose on-disk record size is unknown. Every eligible skeleton must land
    // exactly.
    let exact = *census.payload_end.get("Exact").unwrap_or(&0);
    assert!(
        census.eligible_for_exact > 10_000,
        "only {} skeletons were eligible for an exact landing (full archive: 13,523)",
        census.eligible_for_exact
    );
    assert_eq!(
        exact, census.eligible_for_exact,
        "a skeleton that declares no unsized table must land exactly on the end \
         of its chunk; {:?} did not",
        census.trailing_sizes
    );

    // ---- the sweep must have EXERCISED what it claims to validate --------
    //
    // Each assertion below names a branch and the figure from the full archive,
    // so a run that stops exercising it fails here.

    let keys = census.position_keys + census.rotation_keys + census.scale_keys;
    assert!(
        keys > 20_000_000,
        "only {keys} keyframes (full archive: 35,342,356); the track walk -- the one \
         term the size formula cannot distinguish -- is barely exercised"
    );
    assert!(
        census.with_position > 0 && census.with_rotation > 0 && census.with_scale > 0,
        "a track kind was never populated, so the pos/rot/scale order was only \
         half tested (full archive: 39,415 / 127,168 / 15,312 transforms)"
    );
    assert!(
        census.multi_bone > 5_000,
        "only {} multi-bone skeletons (full archive: 9,249); neither hierarchy predicate had \
         room to discriminate",
        census.multi_bone
    );
    assert!(
        census.bind_pose > 0,
        "no keyless skeleton, so the bind-pose case was \
         never seen (full archive: 14,674 of 23,435)"
    );
    assert!(
        census.composited > 0,
        "no composited skeleton, so the parent-id half of the hierarchy byte was never seen \
         (full archive: 1,407)"
    );

    // Shipped files set bit 28, so the palette compaction is live, and a
    // consumer using the transform index as a palette index is wrong on them.
    assert!(
        census.ancestor_only > 100_000,
        "only {} bit-28 transforms (full archive: 126,707); retail files do set the bit, and \
         this is the assertion that says so",
        census.ancestor_only
    );
    assert!(
        census.billboard > 0,
        "no billboard transform, so the billboard bits 30/31 were \
         never seen in a file (full archive: 11,601)"
    );

    // Every flag bit above the hierarchy byte that retail actually sets is one
    // the client reads.
    assert_eq!(
        census.flag_bits_seen & !DOCUMENTED_FLAG_BITS,
        0,
        "a retail transform set a flag bit the transform flag map does not \
         name; the union seen was {:#010x} (full archive: 0xd400_1f00 -- every \
         documented bit but 29)",
        census.flag_bits_seen
    );

    // ---- The hierarchy byte: what the predicates decided --------------------------------
    //
    // `popCount <= depth` implies `popCount <= index`, so every
    // pop-count-consistent skeleton is also parent-consistent and the parent
    // predicate alone decides nothing. What decides it is *where* the pop
    // reading fails, and whether the header's own final-depth field agrees with
    // the stack arithmetic.
    assert_eq!(
        census.parent_tree_failed, 0,
        "a retail skeleton failed the parent predicate (full archive: 0 of 23,435)"
    );
    assert!(
        census.pop_failed_composited > 0,
        "no composited skeleton has bytes that cannot be pop counts (the full archive has 1,407)"
    );
    assert_eq!(
        census.pop_failed_plain, 0,
        "a skeleton that is not composited has bytes that cannot be pop counts"
    );
    assert!(
        census.plain_multi_bone > 5_000,
        "only {} non-composited multi-bone skeletons (full archive: 7,842)",
        census.plain_multi_bone
    );
    assert_eq!(
        census.plain_multi_bone_pop_exact, census.plain_multi_bone,
        "the pop counts of a multi-bone skeleton do not add up to the header's transform count"
    );
}

/// Records one skeleton's structure, and re-checks every invariant the
/// parser documents as holding.
// Linear like the sweep itself, and for the same reason: the order of the
// checks is what a reader wants to see.
#[allow(clippy::too_many_lines)]
fn record_skeleton(census: &mut Census, s: &Skeleton<'_>) {
    for point in s.action_points() {
        census.action_points = census.action_points.saturating_add(1);
        if point.trailing == [0; 8] {
            census.tail_all_zero = census.tail_all_zero.saturating_add(1);
        } else {
            bump(&mut census.tails, point.trailing);
        }
        bump(&mut census.point_ids, point.id);
    }

    let transforms = s.transforms();
    let count = u32::try_from(transforms.len()).unwrap_or(u32::MAX);
    census.bones = census.bones.saturating_add(u64::from(count));
    bump(&mut census.bone_counts, count);
    bump(
        &mut census.payload_end,
        match s.payload_end() {
            PayloadEnd::Exact => "Exact",
            PayloadEnd::Trailing { unread } => {
                bump(&mut census.trailing_sizes, unread);
                "Trailing"
            }
            PayloadEnd::Unsized { table, .. } => {
                bump(&mut census.unsized_tables, format!("{table:?}"));
                "Unsized"
            }
        },
    );
    if !matches!(s.payload_end(), PayloadEnd::Unsized { .. }) {
        census.eligible_for_exact = census.eligible_for_exact.saturating_add(1);
    }
    if s.is_bind_pose() {
        census.bind_pose = census.bind_pose.saturating_add(1);
    }
    if s.is_composited() {
        census.composited = census.composited.saturating_add(1);
    }
    bump(&mut census.final_depths, s.final_stack_depth());

    // The palette compaction must agree with the flag it is derived from.
    let ancestors = s.ancestor_only_count();
    assert_eq!(
        s.palette_len(),
        count.saturating_sub(ancestors),
        "palette_len must be the transforms with bit 28 clear"
    );
    census.ancestor_only = census.ancestor_only.saturating_add(u64::from(ancestors));
    if ancestors > 0 {
        census.skeletons_with_ancestor_only = census.skeletons_with_ancestor_only.saturating_add(1);
    }

    // Every palette slot must be a distinct index below `palette_len`, and
    // the slots must come out in transform order.
    let mut expected = 0u32;
    for (i, t) in transforms.iter().enumerate() {
        let i = u32::try_from(i).unwrap_or(u32::MAX);
        match s.palette_slot(i) {
            Some(slot) => {
                assert!(!t.is_ancestor_only());
                assert_eq!(slot, expected, "palette slots must be dense and in order");
                assert!(slot < s.palette_len());
                expected = expected.saturating_add(1);
            }
            None => assert!(t.is_ancestor_only(), "only bit 28 may skip a slot"),
        }
        record_transform(census, t);
    }
    assert_eq!(expected, s.palette_len());

    if s.check_key_times().is_ok() {
        census.key_times_ok = census.key_times_ok.saturating_add(1);
    } else {
        census.key_times_failed = census.key_times_failed.saturating_add(1);
    }

    // ---- The two hierarchy predicates, on the same bytes -------------------------
    let parent = s.reads_as_parent_tree();
    let pop = s.reads_as_pop_counts();
    if parent {
        census.parent_tree_ok = census.parent_tree_ok.saturating_add(1);
    } else {
        census.parent_tree_failed = census.parent_tree_failed.saturating_add(1);
    }
    if pop {
        census.pop_counts_ok = census.pop_counts_ok.saturating_add(1);
    } else {
        census.pop_counts_failed = census.pop_counts_failed.saturating_add(1);
        if s.is_composited() {
            census.pop_failed_composited = census.pop_failed_composited.saturating_add(1);
        } else {
            census.pop_failed_plain = census.pop_failed_plain.saturating_add(1);
        }
    }
    if parent && pop {
        census.both_readings_ok = census.both_readings_ok.saturating_add(1);
    }
    if transforms.len() > 1 {
        census.multi_bone = census.multi_bone.saturating_add(1);
        if parent {
            census.multi_bone_parent_ok = census.multi_bone_parent_ok.saturating_add(1);
        }
        if pop {
            census.multi_bone_pop_ok = census.multi_bone_pop_ok.saturating_add(1);
        }
    }
    if transforms.len() > 1 && !s.is_composited() {
        census.plain_multi_bone = census.plain_multi_bone.saturating_add(1);
        // The pop-count reading's tail constraint applied **exactly**: `hdr+0x30`
        // is an independent header field, which the stack arithmetic must land on.
        let mut depth: u32 = 0;
        let mut ok = true;
        for t in transforms {
            let p = u32::from(t.hierarchy_byte().raw());
            if p > depth {
                ok = false;
                break;
            }
            depth = depth.saturating_sub(p).saturating_add(1);
        }
        if ok && depth == u32::from(s.final_stack_depth()) {
            census.plain_multi_bone_pop_exact = census.plain_multi_bone_pop_exact.saturating_add(1);
        }
    }
    bump(
        &mut census.encodings,
        format!("{:?}", s.hierarchy_encoding()),
    );

    // ---- and the hierarchy the encoding actually yields ------------------
    match s.parents() {
        Ok(parents) => {
            census.hierarchy_ok = census.hierarchy_ok.saturating_add(1);
            assert_eq!(parents.len(), transforms.len());
            let mut roots = 0usize;
            for (i, p) in parents.iter().enumerate() {
                match *p {
                    None => roots = roots.saturating_add(1),
                    Some(p) => {
                        // In range, and strictly earlier -- which is what
                        // makes cycles impossible and lets a consumer do one
                        // forward pass with no stack.
                        assert!(
                            usize::try_from(p).unwrap_or(usize::MAX) < i,
                            "transform {i} names parent {p}; a parent must precede its child"
                        );
                    }
                }
            }
            assert!(roots >= 1, "a non-empty hierarchy must have a root");
            bump(&mut census.root_counts, roots);
        }
        Err(_) => census.hierarchy_failed = census.hierarchy_failed.saturating_add(1),
    }
}

/// Records one transform, and re-checks the track views resolve.
fn record_transform(census: &mut Census, t: &Transform<'_>) {
    let [n0, n1, n2] = t.key_counts();
    for n in [n0, n1, n2] {
        assert_ne!(n, 1, "a track holds 0 or >= 2 keys; the parser refuses 1");
    }
    census.position_keys = census.position_keys.saturating_add(u64::from(n0));
    census.rotation_keys = census.rotation_keys.saturating_add(u64::from(n1));
    census.scale_keys = census.scale_keys.saturating_add(u64::from(n2));
    if n0 > 0 {
        census.with_position = census.with_position.saturating_add(1);
    }
    if n1 > 0 {
        census.with_rotation = census.with_rotation.saturating_add(1);
    }
    if n2 > 0 {
        census.with_scale = census.with_scale.saturating_add(1);
    }

    // The three borrowed views must tile the blob exactly.
    assert_eq!(
        t.track_bytes().len(),
        usize::from(n0)
            .saturating_mul(16)
            .saturating_add(usize::from(n1).saturating_mul(20))
            .saturating_add(usize::from(n2).saturating_mul(16)),
        "the blob is n0*16 + n1*20 + n2*16 bytes"
    );
    for (count, len) in [
        (n0, t.position().len()),
        (n1, t.rotation().len()),
        (n2, t.scale().len()),
    ] {
        assert_eq!(count, len);
    }
    // The last key of each track must resolve -- a wrong track boundary
    // shows up here and nowhere else.
    for (a, b) in t.position().times().zip(t.position().times().skip(1)) {
        if a == b {
            census.equal_times = census.equal_times.saturating_add(1);
        } else if b < a {
            census.decreasing_times = census.decreasing_times.saturating_add(1);
        }
    }
    for (a, b) in t.rotation().times().zip(t.rotation().times().skip(1)) {
        if a == b {
            census.equal_times = census.equal_times.saturating_add(1);
        } else if b < a {
            census.decreasing_times = census.decreasing_times.saturating_add(1);
        }
    }
    for (a, b) in t.scale().times().zip(t.scale().times().skip(1)) {
        if a == b {
            census.equal_times = census.equal_times.saturating_add(1);
        } else if b < a {
            census.decreasing_times = census.decreasing_times.saturating_add(1);
        }
    }
    if n0 > 0 {
        assert!(t.position().time(n0.saturating_sub(1)).is_some());
        assert!(t.position().value(n0.saturating_sub(1)).is_some());
    }
    if n1 > 0 {
        assert!(t.rotation().time(n1.saturating_sub(1)).is_some());
        assert!(t.rotation().value(n1.saturating_sub(1)).is_some());
    }
    if n2 > 0 {
        assert!(t.scale().time(n2.saturating_sub(1)).is_some());
        assert!(t.scale().value(n2.saturating_sub(1)).is_some());
    }

    if t.is_billboard() {
        census.billboard = census.billboard.saturating_add(1);
    }
    if t.has_light() {
        census.with_light = census.with_light.saturating_add(1);
    }
    census.flag_bits_seen |= t.flags() & !0xFF;
    let byte = t.hierarchy_byte().raw();
    *census.hierarchy_bytes.entry(byte).or_insert(0) = census
        .hierarchy_bytes
        .get(&byte)
        .copied()
        .unwrap_or(0)
        .saturating_add(1);
}

/// The `Debug` discriminant only: the numbers would make every distinct
/// truncation its own bucket and hide the shape.
fn discriminant<E: std::fmt::Debug>(e: &E) -> String {
    format!("{e:?}")
        .split_once(' ')
        .map_or_else(|| format!("{e:?}"), |(head, _)| head.to_owned())
}

fn bump<K: Ord>(map: &mut BTreeMap<K, usize>, key: K) {
    *map.entry(key).or_insert(0) = map.get(&key).copied().unwrap_or(0).saturating_add(1);
}

fn plaintext(raw: RawStream, census: &mut Census) -> Option<Vec<u8>> {
    match raw.compression {
        Compression::Stored => Some(raw.bytes),
        Compression::Compressed => {
            // The trailer record is not compressed data.
            let (body, len) = eden_container::legacy::split_plain_size_trailer(&raw.bytes)?;
            if u64::from(len) >= MAX_PLAIN {
                census.too_large = census.too_large.saturating_add(1);
                return None;
            }
            let Ok(len) = usize::try_from(len) else {
                census.too_large = census.too_large.saturating_add(1);
                return None;
            };
            let mut out = vec![0u8; len];
            if eden_compress::decompress_into(body, &mut out, None).is_err() {
                census.decompress_failed = census.decompress_failed.saturating_add(1);
                return None;
            }
            Some(out)
        }
    }
}

#[allow(clippy::too_many_lines)]
fn print_census(c: &Census) {
    println!("--- retail Gw.dat -> model skeleton chunks ---");
    println!("directory records swept:   {}", c.records);
    println!("read failed:               {}", c.read_failed);
    println!("decompress failed:         {}", c.decompress_failed);
    println!("over the size ceiling:     {}", c.too_large);
    println!("FFNA containers:           {}", c.ffna);
    println!("model containers:          {}", c.models);
    println!("  container walk failed:   {}", c.model_walk_failed);
    println!("chunk family, per model:");
    println!("  0x0FA1 (runtime):        {}", c.with_runtime_chunk);
    println!("  0x0BB9 (source):         {}", c.with_source_chunk);
    println!("  both:                    {}", c.with_both_chunks);
    println!("  neither:                 {}", c.with_neither_chunk);
    println!("skeletons parsed:          {}", c.parsed);
    println!("  parse errors:            {:?}", c.parse_errors);
    println!("  payload_end:             {:?}", c.payload_end);
    println!(
        "  trailing sizes:          {:?}",
        head(&c.trailing_sizes, 12)
    );
    println!("  stopped by table:        {:?}", c.unsized_tables);
    println!("  eligible for Exact:      {}", c.eligible_for_exact);
    println!("bones decoded:             {}", c.bones);
    println!("  bone-count histogram:    {:?}", head(&c.bone_counts, 16));
    println!("  bind-pose skeletons:     {}", c.bind_pose);
    println!("  composited skeletons:    {}", c.composited);
    println!("keyframes:");
    println!(
        "  position / rot / scale:  {} / {} / {}",
        c.position_keys, c.rotation_keys, c.scale_keys
    );
    println!(
        "  transforms with each:    {} / {} / {}",
        c.with_position, c.with_rotation, c.with_scale
    );
    println!(
        "  key times ok / failed:   {} / {}",
        c.key_times_ok, c.key_times_failed
    );
    println!("flags:");
    println!("  bit 28 (ancestor only):  {}", c.ancestor_only);
    println!(
        "    skeletons carrying it: {}",
        c.skeletons_with_ancestor_only
    );
    println!("  bits 30/31 (billboard):  {}", c.billboard);
    println!("  bit 26 (light):          {}", c.with_light);
    println!("  union of bits >= 8:      {:#010x}", c.flag_bits_seen);
    println!("action points (hdr+0x34, stride 0x18):");
    println!("  records:                 {}", c.action_points);
    println!(
        "  trailing 8 bytes ZERO:   {} of {}",
        c.tail_all_zero, c.action_points
    );
    println!("  distinct non-zero tails: {}", c.tails.len());
    println!("  distinct ids:            {}", c.point_ids.len());
    println!("  ids:                     {:?}", head(&c.point_ids, 16));
    println!("the hierarchy byte:");
    println!(
        "  parent tree ok/failed:   {} / {}",
        c.parent_tree_ok, c.parent_tree_failed
    );
    println!(
        "  pop counts ok/failed:    {} / {}",
        c.pop_counts_ok, c.pop_counts_failed
    );
    println!("  both readings ok:        {}", c.both_readings_ok);
    println!(
        "  multi-bone: n / parent / pop: {} / {} / {}",
        c.multi_bone, c.multi_bone_parent_ok, c.multi_bone_pop_ok
    );
    println!(
        "  no pop counts, composited / not: {} / {}",
        c.pop_failed_composited, c.pop_failed_plain
    );
    println!(
        "  non-composited multi-bone: {} of which pop-exact {}",
        c.plain_multi_bone, c.plain_multi_bone_pop_exact
    );
    println!(
        "  key times equal / decreasing: {} / {}",
        c.equal_times, c.decreasing_times
    );
    println!("  encodings:               {:?}", c.encodings);
    println!(
        "  hierarchy ok / failed:   {} / {}",
        c.hierarchy_ok, c.hierarchy_failed
    );
    println!("  root counts:             {:?}", head(&c.root_counts, 8));
    println!(
        "  hierarchy byte hist:     {:?}",
        head(&c.hierarchy_bytes, 12)
    );
    println!("  final stack depths:      {:?}", head(&c.final_depths, 12));
}

/// The first `n` entries of a histogram, so a long tail does not bury the
/// shape.
fn head<K: Ord + Copy + std::fmt::Debug, V: Copy>(map: &BTreeMap<K, V>, n: usize) -> Vec<(K, V)> {
    map.iter().take(n).map(|(k, v)| (*k, *v)).collect()
}
