//! `3001 → 4001` over the game's archive: the tail walk lands exactly on the
//! end of the chunk, and the header stamps match the client's own.
//!
//! # Why an exact fit is the test
//!
//! The `0x0BB9` format has **no offsets**. Every section begins where the last
//! one ended, so a wrong stride or record-header length does not fail — it
//! mislocates everything after it and still returns plausible numbers. So the
//! test requires [`AnimationTail::consumed_bytes`] to equal the chunk length:
//! the tail is the last thing in the chunk, and a correct walk consumes it to
//! the byte.
//!
//! That covers `bb9.rs`'s section walk, [`SECTION_ORDER`], all six copy-leaf
//! strides and record-header lengths, the texture-animation decode with its
//! two VLE streams, and that header flags `0x0002` and `0x0004` gate **no
//! section**.
//!
//! # And the stamps are the independent check
//!
//! Each tail section stamps a field of the expanded `0x0FA1` header, and
//! stream 2 of the same file id holds the client's copy of that header. So
//! [`AnimationTail::stamps`] is compared field for field against it.
//!
//! # The sample is chosen by content, not by position
//!
//! The test buckets every animated model **by its flags word** and keeps a
//! bounded number per distinct value, so every flag combination present in the
//! archive is represented.
//!
//! `#[ignore]`d: it needs the 4.2 GB retail archive.

// This file's survey and assertion helpers are free functions rather than
// bodies inside a `#[test]`, so `clippy.toml`'s `allow-*-in-tests` does not
// reach them -- it keys on test items, not on the file being a test target.
// The same reasoning as `model_checkpoints.rs`: counting, formatting and
// panicking on a mismatch is what a test does, and the parser under test uses
// `checked_*` and `bounded_count` throughout, which is exactly what the exact-
// fit assertion exists to exercise.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;

use eden_assets::animation::bb9::{BB9_CHUNK_ID, Bb9Chunk};
use eden_assets::animation::bloat::{
    AnimationTail, FLAG_BYTE_ANIMS, FLAG_FILE_TRIGGERS, HeaderStamps, SECTION_ORDER, TrackKind,
};
use eden_assets::animation::fa1::FA1_CHUNK_ID;
use eden_assets::map::MapChunks;
use eden_container::legacy::LegacyArchive;
use eden_core::SourceKey;

use crate::common::{announce_skip, plaintext, skip_reason};

/// FFNA container type of a model.
const MODEL_CONTAINER_TYPE: u8 = 2;

/// The compressed geometry chunk, whose presence marks a model container.
const SOURCE_GEOMETRY_CHUNK_ID: u32 = 3000;

/// Models kept per distinct flags word. Bounded so the run stays quick while
/// every distinct flag combination is still represented.
const PER_FLAG_WORD: usize = 12;

/// Where the flags word sits in the 44-byte `0x0BB9` header.
const FLAGS_OFFSET: usize = 0x08;

/// Everything one sweep of the archive produces: the sample, and the
/// populations the sample is drawn from.
///
/// Separated from the assertions so the test body reads as four claims rather
/// than as a loop with four claims buried in it.
#[derive(Default)]
struct Survey {
    cases: Vec<Case>,
    models: usize,
    animated: usize,
    flag_population: BTreeMap<u32, usize>,
    word_population: BTreeMap<u32, usize>,
    /// flags word -> (how many failed, the first failure's message)
    tail_failures: BTreeMap<u32, (usize, String)>,
    bb9_failures: BTreeMap<u32, (usize, String)>,
    /// Animated models whose tail has, or has not, any section.
    with_tail: usize,
    without_tail: usize,
    sections_seen: BTreeMap<&'static str, usize>,
}

impl Survey {
    fn count_tail(&mut self, tail: &AnimationTail<'_>) {
        let has_tail = !tail.tracks().is_empty()
            || tail.tex_anims().is_some()
            || tail.file_triggers().is_some();
        if has_tail {
            self.with_tail += 1;
        } else {
            self.without_tail += 1;
        }
        for section in tail.tracks() {
            *self
                .sections_seen
                .entry(kind_name(section.kind))
                .or_default() += 1;
        }
        if tail.tex_anims().is_some() {
            *self.sections_seen.entry("TexAnims").or_default() += 1;
        }
        if tail.file_triggers().is_some() {
            *self.sections_seen.entry("FileTriggers").or_default() += 1;
        }
    }
}

/// One model that reached the tail parser.
struct Case {
    file_id: u32,
    flags: u32,
    payload_len: usize,
    consumed: usize,
    stamps: HeaderStamps,
    client_header: Option<[u8; 0x58]>,
}

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn the_animation_tail_walk_lands_exactly_on_the_end_of_every_reachable_chunk() {
    let Some(mut archive) = open_archive() else {
        return;
    };
    let survey = survey_archive(&mut archive);

    assert!(
        survey.animated > 1000,
        "expected thousands of animated models, saw {} -- is this a real Gw.dat?",
        survey.animated
    );
    report_populations(&survey);
    assert_no_parse_failures(&survey);
    assert_exact_fit(&survey);
    assert_stamps_agree_with_the_client(&survey);
    report_unexercised_leaves(&survey);
    assert_tails_are_not_empty(&survey);
}

/// Opens the archive, or `None` for an environmental reason to skip.
fn open_archive() -> Option<LegacyArchive<File>> {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return None;
    };
    match File::open(&path) {
        Ok(file) => {
            println!("archive: {}", path.display());
            Some(LegacyArchive::open(file).expect("parse Gw.dat header/mft/directory"))
        }
        Err(e) => {
            if let Some(reason) = skip_reason(&path, &e) {
                announce_skip(&reason);
                return None;
            }
            panic!("open {}: {e}", path.display());
        }
    }
}

/// Sweeps every directory record, decoding the tail of every animated model
/// and bucketing the sample by flags word.
fn survey_archive(archive: &mut LegacyArchive<File>) -> Survey {
    let ids: Vec<u32> = archive.directory_records().map(|r| r.file_id).collect();
    println!("{} directory records", ids.len());

    let mut per_word: BTreeMap<u32, usize> = BTreeMap::new();
    let mut s = Survey::default();

    for file_id in ids {
        let Some(stream0) = plain_stream(archive, file_id, 0) else {
            continue;
        };
        let Ok(container) = MapChunks::parse(&stream0) else {
            continue;
        };
        if container.container_type != MODEL_CONTAINER_TYPE {
            continue;
        }
        let raw_ids: Vec<u32> = container.iter().map(|c| c.id.raw()).collect();
        if !raw_ids.contains(&SOURCE_GEOMETRY_CHUNK_ID) {
            continue;
        }
        s.models += 1;

        let Some(payload) = container
            .iter()
            .find(|c| c.id.raw() == BB9_CHUNK_ID)
            .map(|c| c.bytes)
        else {
            continue;
        };
        let Some(flags) = header_flags(payload) else {
            continue;
        };
        s.animated += 1;
        *s.word_population.entry(flags).or_default() += 1;
        for flag in SECTION_ORDER {
            if flags & flag != 0 {
                *s.flag_population.entry(flag).or_default() += 1;
            }
        }
        // Every model counts towards what the tails hold, not only the sample.
        if let Ok(chunk) = Bb9Chunk::parse(payload)
            && let Ok(tail) = AnimationTail::read_after(&chunk, payload)
        {
            s.count_tail(&tail);
        }
        // Sample by content: a bounded number per distinct flags word.
        let slot = per_word.entry(flags).or_default();
        if *slot >= PER_FLAG_WORD {
            continue;
        }

        let chunk = match Bb9Chunk::parse(payload) {
            Ok(c) => c,
            Err(e) => {
                // A `bb9` failure is not this test's; record it and move on so the
                // tail's own failures stay readable.
                s.bb9_failures
                    .entry(flags)
                    .or_insert_with(|| (0, format!("{file_id}: {e}")))
                    .0 += 1;
                continue;
            }
        };
        let tail = match AnimationTail::read_after(&chunk, payload) {
            Ok(t) => t,
            Err(e) => {
                // Collected rather than panicked on: failures grouped by flags word
                // show which bit goes wrong.
                s.tail_failures
                    .entry(flags)
                    .or_insert_with(|| {
                        (
                            0,
                            format!(
                                "{file_id}: bb9 consumed {} of {}: {e}",
                                chunk.consumed_bytes(),
                                payload.len()
                            ),
                        )
                    })
                    .0 += 1;
                continue;
            }
        };
        *slot += 1;

        s.cases.push(Case {
            file_id,
            flags,
            payload_len: payload.len(),
            consumed: tail.consumed_bytes(),
            stamps: tail.stamps(),
            client_header: expanded_header(archive, file_id),
        });
    }
    s
}

/// Populations, printed with every ratio -- never a ratio on its own.
fn report_populations(s: &Survey) {
    println!(
        "models with a {SOURCE_GEOMETRY_CHUNK_ID} chunk: {}",
        s.models
    );
    println!(
        "of those, carrying a {BB9_CHUNK_ID:#06x} animation chunk: {}",
        s.animated
    );
    println!("distinct flag words: {}", s.word_population.len());
    println!("tail flag populations over {} animated models:", s.animated);
    for flag in SECTION_ORDER {
        let n = s.flag_population.get(&flag).copied().unwrap_or(0);
        println!("  {flag:#06x}  {n:6}  {:5.1} %", ratio(n, s.animated));
    }
    let sampled_words: BTreeSet<u32> = s.cases.iter().map(|c| c.flags).collect();
    println!(
        "sample: {} models across {} distinct flag words, of {} present (cap {PER_FLAG_WORD} each)",
        s.cases.len(),
        sampled_words.len(),
        s.word_population.len()
    );
}

/// Failures are reported grouped by flags word.
fn assert_no_parse_failures(s: &Survey) {
    let tail_failed: usize = s.tail_failures.values().map(|v| v.0).sum();
    let bb9_failed: usize = s.bb9_failures.values().map(|v| v.0).sum();
    println!(
        "bb9 parse failures: {bb9_failed} across {} flag words",
        s.bb9_failures.len()
    );
    for (word, (n, first)) in &s.bb9_failures {
        println!("  {word:#06x}  {n:5}  {first}");
    }
    println!(
        "tail parse failures: {tail_failed} across {} flag words",
        s.tail_failures.len()
    );
    for (word, (n, first)) in &s.tail_failures {
        println!("  {word:#06x}  {n:5}  {first}");
    }
    assert!(
        s.tail_failures.is_empty() && s.bb9_failures.is_empty(),
        "{tail_failed} tail and {bb9_failed} bb9 parse failures -- see the breakdown above"
    );
}

/// The exact-fit assertion. See the module docs.
fn assert_exact_fit(s: &Survey) {
    let cases = &s.cases;
    let mut misfits: Vec<String> = Vec::new();
    for case in cases {
        if case.consumed != case.payload_len {
            misfits.push(format!(
                "{} flags={:#06x}: consumed {} of {} ({} short)",
                case.file_id,
                case.flags,
                case.consumed,
                case.payload_len,
                case.payload_len.saturating_sub(case.consumed)
            ));
        }
    }
    assert!(
        misfits.is_empty(),
        "{} of {} sampled models did not consume their chunk exactly:\n  {}",
        misfits.len(),
        cases.len(),
        misfits
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n  ")
    );
    println!(
        "EXACT FIT: {} of {} sampled models consumed their {BB9_CHUNK_ID:#06x} chunk to the byte",
        cases.len(),
        cases.len()
    );
}

/// The independent check: our stamps against the ones the retail client wrote.
fn assert_stamps_agree_with_the_client(s: &Survey) {
    let cases = &s.cases;
    let mut compared = 0usize;
    let mut mismatches: Vec<String> = Vec::new();
    for case in cases {
        let Some(client) = case.client_header else {
            continue;
        };
        compared += 1;
        let mut ours = [0u8; 0x58];
        case.stamps.write_into(&mut ours);
        for offset in STAMP_OFFSETS {
            let (a, b) = (byte_at(&ours, offset), byte_at(&client, offset));
            if a != b {
                mismatches.push(format!(
                    "{} flags={:#06x}: +{offset:#04x} ours {a} client {b}",
                    case.file_id, case.flags
                ));
            }
        }
    }
    assert!(
        compared > 0,
        "no stream-2 chunk was read; the stamp check never ran"
    );
    assert!(
        mismatches.is_empty(),
        "{} header-stamp disagreements with the retail client:\n  {}",
        mismatches.len(),
        mismatches
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n  ")
    );
    println!(
        "STAMPS AGREE: {compared} models compared field-for-field against the client's own \
         {FA1_CHUNK_ID:#06x} header"
    );
}

/// The two leaves no retail model exercises, stated rather than assumed.
fn report_unexercised_leaves(s: &Survey) {
    for (flag, name) in [
        (FLAG_BYTE_ANIMS, "DecompByteAnims"),
        (FLAG_FILE_TRIGGERS, "DecompFileTriggers"),
    ] {
        let n = s.flag_population.get(&flag).copied().unwrap_or(0);
        println!("{name} ({flag:#06x}): {n} models, not checked against the archive");
    }
}

/// The nine bytes [`HeaderStamps::write_into`] writes. Compared individually so
/// a failure names the offset.
const STAMP_OFFSETS: [usize; 15] = [
    0x38, 0x39, 0x3A, 0x3B, // vis_tracks, u32
    0x3E, 0x3F, // file_triggers, u16
    0x48, 0x49, 0x4A, 0x4B, // tex_anims, u32
    0x50, 0x51, // color_anims, u16
    0x54, 0x55, 0x57, // cloud_scale, float, coord4f -- 0x56 is byte_anims, always 0
];

/// Most animated models must have a tail section and several kinds must occur,
/// or "the walk consumed the chunk exactly" would hold because it did nothing.
fn assert_tails_are_not_empty(s: &Survey) {
    let total = s.with_tail + s.without_tail;
    println!(
        "reachable models: {total}; with at least one tail section: {} ({:.1} %), \
         without: {}",
        s.with_tail,
        ratio(s.with_tail, total),
        s.without_tail
    );
    println!("sections actually decoded: {:?}", s.sections_seen);
    assert!(
        s.with_tail > 1000,
        "only {} models have a tail section: too few to check the exact fit",
        s.with_tail
    );
    assert!(
        s.sections_seen.len() >= 4,
        "only {} distinct section kinds were decoded: {:?}",
        s.sections_seen.len(),
        s.sections_seen
    );
}

fn kind_name(kind: TrackKind) -> &'static str {
    match kind {
        TrackKind::ColorAnims => "ColorAnims",
        TrackKind::FloatAnims => "FloatAnims",
        TrackKind::ByteAnims => "ByteAnims",
        TrackKind::Coord4fAnims => "Coord4fAnims",
        TrackKind::VisTracks => "VisTracks",
        TrackKind::CloudScaleAnims => "CloudScaleAnims",
    }
}

fn byte_at(bytes: &[u8; 0x58], offset: usize) -> u8 {
    bytes.get(offset).copied().unwrap_or(0)
}

fn ratio(n: usize, total: usize) -> f64 {
    if total == 0 {
        return 0.0;
    }
    // Test-only diagnostic arithmetic on counts far below 2^53.
    #[allow(clippy::cast_precision_loss, reason = "diagnostic percentage")]
    {
        (n as f64) * 100.0 / (total as f64)
    }
}

/// The `0x0BB9` header's flags word, or `None` for a header too short to hold
/// one.
fn header_flags(payload: &[u8]) -> Option<u32> {
    let end = FLAGS_OFFSET.checked_add(4)?;
    let word = payload.get(FLAGS_OFFSET..end)?;
    Some(u32::from_le_bytes(<[u8; 4]>::try_from(word).ok()?))
}

/// The client's own expanded `0x0FA1` header, 88 bytes, from stream 2 of the
/// same file id.
fn expanded_header(archive: &mut LegacyArchive<File>, file_id: u32) -> Option<[u8; 0x58]> {
    let stream2 = plain_stream(archive, file_id, 2)?;
    let container = MapChunks::parse(&stream2).ok()?;
    let chunk = container.iter().find(|c| c.id.raw() == FA1_CHUNK_ID)?;
    let head = chunk.bytes.get(..0x58)?;
    <[u8; 0x58]>::try_from(head).ok()
}

/// One decompressed stream of one file id, or `None` if it is absent or will
/// not decode.
fn plain_stream(archive: &mut LegacyArchive<File>, file_id: u32, stream: u16) -> Option<Vec<u8>> {
    let raw = archive
        .read_raw(SourceKey::Archive { file_id, stream })
        .ok()?;
    plaintext(raw)
}
