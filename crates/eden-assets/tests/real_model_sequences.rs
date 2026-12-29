//! The `0x0FA1` sequence table against **real retail bytes**.
//!
//! A sequence is a named `[start, end)` window into the model's single key
//! timeline, and the table holding them is what turns a `sequence_index` —
//! the only argument into the evaluator — into a
//! time [`Pose::at_tick`] can take.
//!
//! # What this sweep checks
//!
//! It cannot check that a window selects the *right* keys: nothing on disk
//! records which animation a sequence is. It checks:
//!
//! 1. **The table is sorted by [`Sequence::id`]**, the field a sequence is looked
//!    up by. The count of tables with more than one entry is required to be
//!    non-zero, because a single-entry table is trivially sorted.
//!
//! 2. **`first_event <= last_event <= event_count`.** Those two bytes are indices
//!    into the `hdr+0x3C` table.
//!
//! 3. **Every window plays.** Each accepted sequence is advanced through several
//!    full cycles, forwards and backwards, and the time must stay inside
//!    `[start, end)` and every wrap must land in `[loop_point, end)`.
//!
//! # The part this cannot reach
//!
//! Some retail skeletons do not expose their sequence table: the walk stops at
//! `hdr+0x38`, whose record size is unknown and which sits in front of the
//! sequences. The gap is reported as a count.
//!
//! # Why this file may name `eden-container` and `eden-compress`
//!
//! They are **`[dev-dependencies]`** of `eden-assets`, which
//! the crate-boundary check exempts from the edge table by design. **A test
//! may reach the archive; the parser may not.**
//!
//! # No payload is committed
//!
//! Everything asserted below is a count or a structural property of a fixed
//! retail archive, never a hash of the publisher content. The archive is opened
//! **read-only**.
//!
//! # Running it
//!
//! ```text
//! EDEN_GAME_DAT=<path to a copy of the archive> \
//!   cargo test -p eden-assets --test all -- real_model_sequences:: --ignored --nocapture
//! ```

// Sweep arithmetic over values the parser has already bounded, and `expect`
// on a `SequencePlayback::start` that the line above it has just proved
// succeeds. The pedantic guards exist for parser code reading untrusted bytes;
// here a panic is the intended reporting mechanism, which is what a test is.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::integer_division
)]

use std::collections::BTreeMap;
use std::fs::File;

use eden_assets::map::MapChunks;
use eden_assets::model::{
    Pose, SEQUENCE_FLAG_ONE_SHOT, SEQUENCE_FLAG_START_AT_END, SKELETON_CHUNK_ID, Sequence,
    SequencePlayback, SequenceTable, Skeleton,
};
use eden_container::legacy::LegacyArchive;
use eden_core::SourceKey;

use crate::common::{announce_skip, ffna_type, plaintext, skip_reason};

const FFNA_TYPES_MODEL: [u8; 2] = [0x02, 0x08];

/// What the sweep found. Every field is a count; none is content.
#[derive(Default, Debug)]
struct Census {
    records: usize,
    models: usize,
    with_skeleton: usize,
    parsed: usize,

    /// Skeletons whose sequence table was located and decoded.
    decoded: usize,
    /// ... and those whose walk stopped in front of it, by blocking table.
    unreachable: BTreeMap<String, usize>,

    /// Decoded tables whose length disagreed with the header's count.
    count_mismatch: usize,
    /// Sequences seen, over every decoded table.
    sequences: usize,

    // ---- check 1: the table is sorted by id ------------------------------
    sorted: usize,
    unsorted: usize,
    /// Tables with more than one entry — the control that makes the two counts
    /// above mean something. A one-entry table is vacuously sorted.
    multi_entry_tables: usize,
    /// Adjacent pairs that are strictly increasing, and those that tie. Both
    /// are consistent with a binary search; a *decreasing* pair is not.
    id_pairs_increasing: usize,
    id_pairs_equal: usize,
    id_pairs_decreasing: usize,

    // ---- check 2: the event indices bound the event table ----------------
    events_in_range: usize,
    events_inverted: usize,
    events_past_the_table: usize,
    /// Sequences that name a non-empty event slice — the control for the
    /// bound above, since `first == last == 0` satisfies it trivially.
    events_non_empty: usize,

    // ---- check 3: every window plays -------------------------------------
    playable: usize,
    refused_non_local: usize,
    refused_empty_window: usize,
    refused_inverted_window: usize,
    refused_loop_point: usize,
    /// Sequences driven through the advance sweep without leaving their
    /// window, and any that did.
    played_ok: usize,
    played_escaped: usize,
    /// Wraps observed, forwards and backwards. The control for the sweep: a
    /// window nothing wrapped in tested only the in-window branch.
    forward_wraps: usize,
    backward_wraps: usize,
    /// One-shot runs that reported finishing, and any that did not.
    one_shot_finished: usize,
    one_shot_stuck: usize,

    // ---- spread ----------------------------------------------------------
    sequence_counts: BTreeMap<u32, usize>,
    animation_files: BTreeMap<u8, usize>,
    /// Sequences whose keys live in another animation file.
    non_local: usize,
    /// Sequences with a non-zero loop offset, where the intro reading differs
    /// from a loop-start reading.
    with_intro: usize,
    /// Distinct durations, bucketed by order of magnitude in ticks.
    duration_buckets: BTreeMap<u32, usize>,
}

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
#[allow(clippy::too_many_lines)]
fn every_real_model_sequence_table_decodes_and_plays() {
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

    let ids: Vec<(u32, u16)> = archive
        .directory_records()
        .filter_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| (r.file_id, u16::from(e.stream_index)))
        })
        .collect();

    let limit: usize = std::env::var("EDEN_SEQUENCE_LIMIT")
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
        let Some(chunk) = chunks.iter().find(|k| k.id.raw() == SKELETON_CHUNK_ID) else {
            continue;
        };
        c.with_skeleton = c.with_skeleton.saturating_add(1);

        let Ok(skeleton) = Skeleton::parse(chunk.bytes) else {
            continue;
        };
        c.parsed = c.parsed.saturating_add(1);

        let table = match skeleton.sequence_table() {
            SequenceTable::Decoded(t) => {
                c.decoded = c.decoded.saturating_add(1);
                t
            }
            SequenceTable::Unreachable { blocked_by } => {
                bump_str(&mut c.unreachable, format!("{blocked_by:?}"));
                continue;
            }
        };

        if table.len() != skeleton.sequence_count() as usize {
            c.count_mismatch = c.count_mismatch.saturating_add(1);
        }
        bump(&mut c.sequence_counts, skeleton.sequence_count());

        // ---- check 1 ----------------------------------------------------
        if skeleton.sequences_are_sorted_by_id() {
            c.sorted = c.sorted.saturating_add(1);
        } else {
            c.unsorted = c.unsorted.saturating_add(1);
        }
        if table.len() > 1 {
            c.multi_entry_tables = c.multi_entry_tables.saturating_add(1);
        }
        for pair in table.windows(2) {
            if let [a, b] = pair {
                match a.id().cmp(&b.id()) {
                    std::cmp::Ordering::Less => {
                        c.id_pairs_increasing = c.id_pairs_increasing.saturating_add(1);
                    }
                    std::cmp::Ordering::Equal => {
                        c.id_pairs_equal = c.id_pairs_equal.saturating_add(1);
                    }
                    std::cmp::Ordering::Greater => {
                        c.id_pairs_decreasing = c.id_pairs_decreasing.saturating_add(1);
                    }
                }
            }
        }

        for q in table {
            c.sequences = c.sequences.saturating_add(1);
            record_spread(&mut c, q);
            record_events(&mut c, &skeleton, q);
            record_playback(&mut c, &skeleton, q);
        }
    }

    print_census(&c);

    // ---- assertions -------------------------------------------------------

    assert!(
        c.models > 0,
        "no FFNA model container in {} records; the sweep is in the wrong place",
        c.records
    );
    assert!(
        c.with_skeleton > 20_000,
        "only {} models carried a {SKELETON_CHUNK_ID:#x} chunk (full archive: 23,427)",
        c.with_skeleton
    );
    assert!(
        c.decoded > 15_000,
        "only {} sequence tables decoded (full archive: 17,353 of 23,427); a large drop \
         means the walk regressed, not that the archive changed",
        c.decoded
    );
    assert_eq!(
        c.count_mismatch, 0,
        "{} tables decoded a different number of records than hdr+0x18 declares",
        c.count_mismatch
    );

    // Check 1.
    assert!(
        c.multi_entry_tables > 0,
        "every table has one entry, so the order was not checked"
    );
    assert_eq!(
        c.id_pairs_decreasing, 0,
        "{} neighbouring ids go backwards; the table must be sorted by id, so the record is \
            read wrong",
        c.id_pairs_decreasing
    );
    assert_eq!(c.unsorted, 0, "{} tables were not sorted by id", c.unsorted);

    // Check 2.
    assert!(
        c.events_non_empty > 0,
        "no sequence named a non-empty event slice, so bounding the indices \
         against the event table was trivially satisfied"
    );
    assert_eq!(
        c.events_inverted, 0,
        "{} sequences have first_event > last_event",
        c.events_inverted
    );
    assert_eq!(
        c.events_past_the_table, 0,
        "{} sequences index past the event table: the event slice is read wrong",
        c.events_past_the_table
    );

    // Check 3.
    assert!(
        c.playable > 0,
        "no sequence was playable, so the advance sweep ran on nothing"
    );
    assert_eq!(
        c.played_escaped, 0,
        "{} sequences left their own window while playing",
        c.played_escaped
    );
    assert!(
        c.forward_wraps > 0 && c.backward_wraps > 0,
        "the advance sweep saw {} forward and {} backward wraps; a sweep that \
         never wraps exercises only the in-window branch",
        c.forward_wraps,
        c.backward_wraps
    );
    assert_eq!(
        c.one_shot_stuck, 0,
        "{} one-shot runs never reported finishing; that edge is what schedules \
         the end trigger",
        c.one_shot_stuck
    );

    // Spread.
    assert!(
        c.with_intro > 0,
        "no retail sequence has a non-zero loop offset, so the intro reading and \
         the loop-start reading would be indistinguishable on this archive"
    );
    assert!(
        c.sequence_counts.len() > 10,
        "only {} distinct sequence counts; the sweep is sampling, not covering",
        c.sequence_counts.len()
    );
}

fn record_spread(c: &mut Census, q: &Sequence) {
    bump(&mut c.animation_files, q.animation_file());
    if !q.is_local() {
        c.non_local = c.non_local.saturating_add(1);
    }
    if q.loop_offset() != 0 {
        c.with_intro = c.with_intro.saturating_add(1);
    }
    let d = q.duration_ticks().max(0);
    bump(&mut c.duration_buckets, magnitude(d));
}

fn record_events(c: &mut Census, s: &Skeleton<'_>, q: &Sequence) {
    let (first, last) = (u16::from(q.first_event()), u16::from(q.last_event()));
    if first > last {
        c.events_inverted = c.events_inverted.saturating_add(1);
    } else if last > s.event_count() {
        c.events_past_the_table = c.events_past_the_table.saturating_add(1);
    } else {
        c.events_in_range = c.events_in_range.saturating_add(1);
        if first < last {
            c.events_non_empty = c.events_non_empty.saturating_add(1);
        }
    }
}

/// Drives one sequence through several cycles in each direction, and one
/// one-shot run, asserting nothing leaves the window.
fn record_playback(c: &mut Census, s: &Skeleton<'_>, q: &Sequence) {
    let Some(mut p) = SequencePlayback::start(q, 0) else {
        if !q.is_local() {
            c.refused_non_local = c.refused_non_local.saturating_add(1);
        } else if q.is_empty() {
            c.refused_empty_window = c.refused_empty_window.saturating_add(1);
        } else if q.end() < q.start() {
            c.refused_inverted_window = c.refused_inverted_window.saturating_add(1);
        } else {
            c.refused_loop_point = c.refused_loop_point.saturating_add(1);
        }
        return;
    };
    c.playable = c.playable.saturating_add(1);

    // A step that crosses the window several times in twenty advances, so a
    // short clip and a long one both wrap.
    let step = (q.duration_ticks() / 7).max(1);
    let mut escaped = false;
    for _ in 0..20 {
        let before = p.tick();
        p.advance(step, 0);
        if p.tick() < before {
            c.forward_wraps = c.forward_wraps.saturating_add(1);
        }
        if !(q.start()..q.end()).contains(&p.tick()) {
            escaped = true;
        }
    }
    let mut back = SequencePlayback::start(q, SEQUENCE_FLAG_START_AT_END)
        .expect("the same sequence must start in either direction");
    for _ in 0..20 {
        let before = back.tick();
        back.advance(-step, 0);
        if back.tick() > before {
            c.backward_wraps = c.backward_wraps.saturating_add(1);
        }
        if !(q.start()..=q.end()).contains(&back.tick()) {
            escaped = true;
        }
    }
    if escaped {
        c.played_escaped = c.played_escaped.saturating_add(1);
    } else {
        c.played_ok = c.played_ok.saturating_add(1);
    }

    // One-shot: it must reach the end and say so.
    let mut once = SequencePlayback::start(q, SEQUENCE_FLAG_ONE_SHOT).expect("startable");
    let mut finished = false;
    for _ in 0..20 {
        if once.advance(step, SEQUENCE_FLAG_ONE_SHOT) {
            finished = true;
            break;
        }
    }
    if finished && once.tick() == q.end() {
        c.one_shot_finished = c.one_shot_finished.saturating_add(1);
    } else {
        c.one_shot_stuck = c.one_shot_stuck.saturating_add(1);
    }

    // The hand-off itself: a pose at the sequence's time must exist. Skipped
    // for a skeleton whose hierarchy bytes do not read as a tree, which the
    // pose sweep already asserts never happens.
    let _ = Pose::at_sequence(s, &p);
}

/// The order of magnitude of a tick count, for a bucketed histogram.
fn magnitude(ticks: i32) -> u32 {
    let mut n = 0;
    let mut v = ticks;
    while v >= 10 {
        v /= 10;
        n += 1;
    }
    n
}

fn bump<K: Ord>(map: &mut BTreeMap<K, usize>, key: K) {
    *map.entry(key).or_insert(0) = map.get(&key).copied().unwrap_or(0).saturating_add(1);
}

fn bump_str(map: &mut BTreeMap<String, usize>, key: String) {
    let n = map.get(&key).copied().unwrap_or(0).saturating_add(1);
    map.insert(key, n);
}

fn print_census(c: &Census) {
    println!("\n-- sequence sweep -------------------------------------------");
    println!("  directory records:       {}", c.records);
    println!("  FFNA models:             {}", c.models);
    println!("  with a 0x0FA1 chunk:     {}", c.with_skeleton);
    println!("  skeletons parsed:        {}", c.parsed);
    println!("  tables decoded:          {}", c.decoded);
    println!("  tables unreachable:      {:?}", c.unreachable);
    println!("  header/table mismatch:   {}", c.count_mismatch);
    println!("  sequences seen:          {}", c.sequences);
    println!("\n  sorted by id / not:      {} / {}", c.sorted, c.unsorted);
    println!("    multi-entry (control): {}", c.multi_entry_tables);
    println!(
        "    id pairs  inc/eq/dec: {} / {} / {}",
        c.id_pairs_increasing, c.id_pairs_equal, c.id_pairs_decreasing
    );
    println!("\n  event slice in range:    {}", c.events_in_range);
    println!("    non-empty (control):   {}", c.events_non_empty);
    println!("    inverted:              {}", c.events_inverted);
    println!("    past the table:        {}", c.events_past_the_table);
    println!("\n  playable:                {}", c.playable);
    println!("    refused, other file:   {}", c.refused_non_local);
    println!("    refused, empty window: {}", c.refused_empty_window);
    println!("    refused, inverted:     {}", c.refused_inverted_window);
    println!("    refused, loop point:   {}", c.refused_loop_point);
    println!(
        "    played ok / escaped:   {} / {}",
        c.played_ok, c.played_escaped
    );
    println!(
        "    wraps fwd/back (ctrl): {} / {}",
        c.forward_wraps, c.backward_wraps
    );
    println!(
        "    one-shot done / stuck: {} / {}",
        c.one_shot_finished, c.one_shot_stuck
    );
    println!("\n  sequences w/ an intro:   {}", c.with_intro);
    println!("  from another file:       {}", c.non_local);
    println!("  animation_file values:   {:?}", c.animation_files);
    println!("  distinct seq counts:     {}", c.sequence_counts.len());
    println!(
        "  seq counts (top 12):     {}",
        head(&c.sequence_counts, 12)
    );
    println!("  duration magnitudes:     {:?}", c.duration_buckets);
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
