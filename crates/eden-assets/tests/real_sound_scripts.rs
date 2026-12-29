//! The sound-script decoder against **real retail bytes**.
//!
//! This test checks `eden_assets::sound`'s 48-entry opcode-length table against
//! real script files.
//!
//! # What the walk checks
//!
//! Every opcode's total size is `1 + immediate bytes`, and only six of the 48
//! carry an immediate. So one wrong length makes every later byte read as the
//! wrong thing, and 208 of the 256 byte values are not opcodes at all.
//!
//! A script that walks cleanly must also **end on the terminator the loader
//! appended**, and every constant-pool index a `PLAY`/`PLAY_MUSIC` is handed by
//! a preceding `PUSH_IMM` must **resolve inside the string table that shipped
//! beside it**.
//!
//! The walk above checks the length table and nothing else: no assertion in
//! it can fail on an opcode's stack effect. Two further tests **run the interpreter**. One runs every script
//! and asserts depth 0 at `END`, a prediction made from outside the VM. The
//! other runs the eight UI scripts over many seeds and
//! checks each voice against their op listing.
//!
//! # What is swept
//!
//! Eden's own asset container, read-only, never written. It holds the
//! complete downloaded asset set rather than a sample. The predicate for
//! every count below is stated where the census is printed: *live
//! (non-tombstone) entries of the newest index snapshot under
//! `<root>/index/`, with its delta log replayed*.
//!
//! # No payload is committed
//!
//! Everything asserted below is a count or a structural property. No hash and
//! no byte of the publisher content appears in this file or in its output beyond
//! aggregate counts and a filename-extension histogram.
//!
//! # Running it
//!
//! ```text
//! cargo test -p eden-assets --test all -- real_sound_scripts:: --ignored --nocapture
//! ```
//!
//! `EDEN_SOUND_LIMIT=<n>` stops after `n` assets, for a quick pass.
//! `EDEN_DATA_DIR` overrides where the container is looked for, exactly as it
//! does for the client. `EDEN_REQUIRE_GAME_DAT=1` turns every skip below into a
//! failure, as it does for the archive-gated tests: under it, a missing or
//! empty container cannot report green.
//!
//! `#[ignore]`d because it needs a populated container. **The skip path is not
//! ignored** and runs everywhere — the branch that executes on every machine
//! without the archive is the one most likely to rot unnoticed.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use eden_assets::map::MapChunks;
use eden_assets::sound::{
    BYTECODE_CHUNK_ID, Context, Effect, Opcode, Operand, STRING_POOL_CHUNK_ID, ScriptDecodeError,
    ScriptEnv, ScriptRng, SoundScript, StopReason,
};
use eden_container::Container;
use eden_container::format::index::IndexSnapshot;
use eden_container::location::CONTAINER_DIR_NAME;

use crate::common::{announce_skip, ffna_type};

/// The `AMP` audio wrapper's three-byte magic. Counted here
/// in the same sweep, and one pass over the archive is
/// cheaper than two.
const AMP_MAGIC: [u8; 3] = *b"AMP";

/// Below this size an asset is never streamed.
const STREAM_SIZE_GATE: usize = 0x0004_0001;

/// The `ffna` type byte of a sound script; every other type is played as
/// MP3.
const SCRIPT_FFNA_TYPE: u8 = 8;

/// What the sweep found. Every field is a count; none is content.
#[derive(Default, Debug)]
struct Census {
    live_entries: usize,
    read_failed: usize,
    /// Assets whose first four bytes are `ffna`.
    ffna: usize,
    /// Every FFNA container type byte seen, and how many carried it.
    ffna_types: BTreeMap<u8, usize>,
    /// FFNA containers that failed the container walk.
    container_walk_failed: usize,
    /// The set of raw chunk ids each FFNA container carries, as a histogram
    /// over the *sorted id list*. This is what identifies a script by shape
    /// rather than by guess.
    chunk_id_sets: BTreeMap<String, usize>,
    /// Containers of a type other than 8 carrying chunks 1 and 2, by type
    /// byte: not sound scripts, so not walked.
    shaped_not_scripts: BTreeMap<u8, usize>,
    /// Type-8 containers carrying **both** chunk 1 and chunk 2 at variant 0,
    /// stage 0.
    script_shaped: usize,
    /// Those, split by container type byte.
    script_types: BTreeMap<u8, usize>,
    /// Script-shaped containers whose whole byte-code walked with no decode
    /// error at all.
    walked_clean: usize,
    /// Every distinct decode error, by discriminant.
    decode_errors: BTreeMap<String, usize>,
    /// Clean walks whose final instruction is the terminator the loader
    /// appended — i.e. the byte-code chunk itself ended on an instruction
    /// boundary.
    ended_on_terminator: usize,
    /// Total instructions decoded.
    instructions: u64,
    /// Opcode histogram over every instruction decoded.
    opcodes: BTreeMap<u8, u64>,
    /// Byte-code lengths seen, so "it decoded" is not secretly "it was empty".
    bytecode_bytes: u64,
    longest_bytecode: usize,
    /// Constant-pool entries seen, and scripts carrying none.
    pool_entries: u64,
    empty_pools: usize,
    /// UTF-16 unit lengths of constant-pool entries. Retail entries are two
    /// units long, because an engine "path" here is the two-character
    /// **encoded file id** the rest of the `.dat` uses, not a filename.
    pool_unit_lengths: BTreeMap<usize, usize>,
    /// Entries that decode as an encoded file id under
    /// `id = n0 + n1*0xff00 - 0xff00ff` (valid iff `n0 > 0xff && n1 > 0xff`).
    pool_encoded_ids: usize,
    pool_not_encoded_ids: usize,
    /// Distinct decoded ids, and how many of them the container actually
    /// holds.
    referenced_ids: usize,
    referenced_present: usize,
    referenced_absent: usize,
    /// First four bytes of every referenced asset that is present, grouped.
    referenced_kinds: BTreeMap<String, usize>,
    /// `PUSH_IMM n` immediately followed by `PLAY` or `PLAY_MUSIC`: the
    /// constant-pool index the opcode will be handed.
    literal_name_indices: usize,
    literal_name_index_resolved: usize,
    literal_name_index_unresolved: usize,
    /// Scripts carrying at least one `PLAY_MUSIC`.
    with_play_music: usize,
    with_play: usize,
    /// Assets whose first three bytes are the `AMP` magic.
    amp: usize,
    /// Of those, how many are at or above the stream size gate.
    amp_at_or_above_gate: usize,
    /// Of those, how many carry a non-zero head/tail trim pair.
    amp_with_trims: usize,
}

#[test]
#[ignore = "requires a populated eden.container; not present in CI"]
#[allow(
    clippy::too_many_lines,
    reason = "a linear script -- open, sweep, classify, walk, report -- whose step order is the thing a reader wants to see, matching tests/real_model_geometry.rs"
)]
fn every_real_sound_script_walks_against_the_opcode_table() {
    let Some(root) = container_root() else {
        return;
    };
    let Some(index_path) = newest_index(&root) else {
        announce_skip(&format!("{} has no index/*.idx snapshot", root.display()));
        return;
    };
    let index_bytes = match fs::read(&index_path) {
        Ok(b) => b,
        Err(e) => {
            announce_skip(&format!("cannot read {}: {e}", index_path.display()));
            return;
        }
    };
    let mut snapshot = IndexSnapshot::parse(&index_bytes).expect("parse the index snapshot");
    let container = Container::open(&root).expect("open the container read-only");
    replay_log(&mut snapshot, &index_path, &container);

    let limit: usize = std::env::var("EDEN_SOUND_LIMIT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(usize::MAX);

    let mut census = Census::default();
    let mut referenced = std::collections::BTreeSet::new();
    println!(
        "predicate: live entries of {} (generation {})",
        index_path.display(),
        snapshot.generation()
    );

    for entry in snapshot.entries().iter().filter(|e| !e.tombstone) {
        census.live_entries = census.live_entries.saturating_add(1);
        if census.live_entries > limit {
            break;
        }
        let Ok(plain) = container.read(entry.id) else {
            census.read_failed = census.read_failed.saturating_add(1);
            continue;
        };
        record_amp(&mut census, &plain);

        let Some(kind) = ffna_type(&plain) else {
            continue;
        };
        census.ffna = census.ffna.saturating_add(1);
        bump(&mut census.ffna_types, kind);

        let Ok(chunks) = MapChunks::parse(&plain) else {
            census.container_walk_failed = census.container_walk_failed.saturating_add(1);
            continue;
        };
        let mut ids: Vec<u32> = chunks
            .iter()
            .filter(|c| c.id.variant == 0 && c.id.stage == 0)
            .map(|c| c.id.base.id())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        bump(&mut census.chunk_id_sets, format!("{ids:?}"));

        if !(ids.contains(&STRING_POOL_CHUNK_ID) && ids.contains(&BYTECODE_CHUNK_ID)) {
            continue;
        }
        // Only `ffna` type 8 is a sound script. A container of another type that
        // merely carries chunks 1 and 2 is never run as one, so it is counted, not
        // walked (the full archive has one such container: file 5, type 4, chunks
        // 0, 1 and 2).
        if kind != SCRIPT_FFNA_TYPE {
            bump(&mut census.shaped_not_scripts, kind);
            continue;
        }
        census.script_shaped = census.script_shaped.saturating_add(1);
        bump(&mut census.script_types, kind);

        let Ok(script) = SoundScript::from_container(&plain) else {
            // Unreachable given the id check above, but a count is cheaper
            // than an assumption.
            census.container_walk_failed = census.container_walk_failed.saturating_add(1);
            continue;
        };
        record_script(&mut census, &script, &mut referenced);
    }

    // Every name a script pushes is an encoded file id, and the assets it
    // names must be in the same archive.
    census.referenced_ids = referenced.len();
    for id in &referenced {
        let asset = eden_core::AssetId::from_raw(u64::from(*id));
        match container.read(asset) {
            Ok(bytes) => {
                census.referenced_present = census.referenced_present.saturating_add(1);
                bump(&mut census.referenced_kinds, magic_group(&bytes));
            }
            Err(_) => census.referenced_absent = census.referenced_absent.saturating_add(1),
        }
    }

    print_census(&census, &index_path);

    // ---- the sweep must have EXERCISED what it claims to validate --------

    assert!(
        census.live_entries > 0,
        "the index snapshot at {} holds no live entry; the sweep is in the \
         wrong place, not the format",
        index_path.display()
    );
    assert!(
        census.ffna > 0,
        "not one asset carried the `ffna` magic in {} live entries",
        census.live_entries
    );

    // If this fails, sound scripts are not in the container under this shape,
    // which is not a fault of the decoder.
    assert!(
        census.script_shaped > 0,
        "no `ffna` container carries both chunk {STRING_POOL_CHUNK_ID} and \
         chunk {BYTECODE_CHUNK_ID} at variant 0 / stage 0, which is the shape \
         the client's script loader reads. Chunk-id sets seen: {:?}",
        head(&census.chunk_id_sets, 24)
    );

    // ---- and then the table itself ---------------------------------------

    assert_eq!(
        census.decode_errors.len(),
        0,
        "a retail script failed to decode against the opcode-length table: {:?}. \
         That disproves the opcode-length table, which is what this test is for.",
        census.decode_errors
    );
    assert_eq!(
        census.walked_clean, census.script_shaped,
        "every script-shaped container must walk end to end"
    );
    assert_eq!(
        census.ended_on_terminator, census.walked_clean,
        "a clean walk must land exactly on the loader's appended END; landing \
         short of it means the byte-code chunk does not end on an instruction \
         boundary, which is the signature of a wrong length"
    );
    assert!(
        census.instructions > 0 && census.bytecode_bytes > 0,
        "the scripts were located but every one was empty"
    );
    assert_eq!(
        census.literal_name_index_unresolved, 0,
        "a `PUSH_IMM n; PLAY` named constant-pool entry {} of a table that does \
         not hold it. The byte-code and the string chunk are framed \
         independently, so this is the check a mis-phased walk fails.",
        census.literal_name_index_unresolved
    );
    assert!(
        census.literal_name_index_resolved > 0,
        "no `PUSH_IMM n; PLAY` pair was seen at all, so the coupling between \
         the byte-code and the constant pool was never tested"
    );
    assert!(
        census.with_play_music > 0,
        "no retail script carries PLAY_MUSIC, which is the only route to \
         music in the client"
    );

    // ---- the constant pool, and what it actually names --------------------
    //
    // Retail entries are the two-character **encoded file id** the rest of the
    // `.dat` uses, not a filename: `id = n0 + n1*0xff00 - 0xff00ff`.
    assert_eq!(
        census.pool_not_encoded_ids, 0,
        "a constant-pool entry is not a two-character encoded file id (full archive: 55,635 of 55,635 are)"
    );
    assert!(
        census.referenced_present > 25_000,
        "only {} of the {} distinct ids the scripts name are in the archive (full archive: 30,813 present, 499 absent)",
        census.referenced_present,
        census.referenced_ids
    );
    let audio: usize = census
        .referenced_kinds
        .iter()
        .filter(|(kind, _)| kind.as_str() != "ffna" && kind.as_str() != "ATEX/ATTX")
        .map(|(_, n)| *n)
        .sum();
    assert!(
        audio.saturating_mul(100) >= census.referenced_present.saturating_mul(99),
        "only {audio} of {} referenced files are audio: the scripts are read wrong",
        census.referenced_present
    );

    // ---- and the shape finding this sweep produced ------------------------
    //
    // Every script-shaped container carries FFNA type byte 8: 27,849 of the
    // 27,888 type-8 containers in the archive are sound scripts, so type 8 does
    // not only mean "model".
    assert_eq!(
        census.script_types.keys().copied().collect::<Vec<u8>>(),
        vec![8],
        "sound scripts were expected only at FFNA type 8 (full archive: 27,849 of 27,888 type-8 containers)"
    );
}

/// Re-entries the VM census gives one script before it stops waiting for
/// `END`. Between runs every voice and track the script started is reported
/// finished, so `WAIT_PLAYBACK` and a `PUSH_MUSIC_PLAYING` loop make progress.
const MAX_RUNS: usize = 64;

/// How one script's run ended, in the VM census.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum VmEnd {
    /// `END` executed, with this many slots left on the operand stack.
    End {
        depth: usize,
    },
    /// Still yielding after [`MAX_RUNS`] re-entries: a looping script.
    StillRunning,
    /// A `WAIT` faulted and halted the context.
    WaitFault,
    /// A jump left the byte-code.
    RanOffTheEnd,
    BudgetExhausted,
    DecodeFault,
}

/// Runs `script` from a fresh context until it ends, re-entering it up to
/// [`MAX_RUNS`] times. Returns how it ended and the soft faults it raised.
fn run_to_end(script: &SoundScript, seed: u32) -> (VmEnd, u32, Vec<Effect>) {
    let mut ctx = Context::new();
    let mut env = ScriptEnv {
        rng: ScriptRng::new(seed),
        ..ScriptEnv::default()
    };
    let mut faults: u32 = 0;
    let mut effects = Vec::new();
    for _ in 0..MAX_RUNS {
        let outcome = ctx.run(script, &mut env);
        faults = faults.saturating_add(outcome.soft_faults);
        effects.extend(outcome.effects);
        ctx.set_live_voices(0);
        ctx.set_music_playing(false);
        let end = match outcome.stop {
            // `Halted` after executing something is `END`: every other way
            // to halt reports its own stop reason.
            StopReason::Halted => VmEnd::End {
                depth: ctx.stack().len(),
            },
            StopReason::Wait if ctx.is_halted() => VmEnd::WaitFault,
            StopReason::Wait | StopReason::BlockedOnPlayback => continue,
            StopReason::Ended => VmEnd::RanOffTheEnd,
            StopReason::BudgetExhausted => VmEnd::BudgetExhausted,
            StopReason::Fault(_) => VmEnd::DecodeFault,
        };
        return (end, faults, effects);
    }
    (VmEnd::StillRunning, faults, effects)
}

/// The retail sweep **runs the VM**, and asserts a prediction made from outside
/// it.
///
/// **The prediction**: the script compiler emits stack-balanced statements,
/// so a correct VM leaves **depth 0 at `END`** on every script that reaches
/// `END`. A VM that gets an opcode's stack effect wrong breaks it on every
/// script using that opcode. Exceptions would be listed here by id, not
/// absorbed by weakening the assertion.
///
/// **Scope:** the prediction covers only scripts that reach `END`. The
/// looping scripts still yielding after [`MAX_RUNS`] re-entries (1,324 of
/// 27,699 in the full archive) are outside it, so a green result says nothing about
/// their stack depth.
#[test]
#[ignore = "requires a populated eden.container; not present in CI"]
fn every_real_sound_script_that_ends_ends_with_an_empty_stack() {
    let Some(root) = container_root() else {
        return;
    };
    let Some(index_path) = newest_index(&root) else {
        announce_skip(&format!("{} has no index/*.idx snapshot", root.display()));
        return;
    };
    let index_bytes = fs::read(&index_path).expect("read the index snapshot");
    let mut snapshot = IndexSnapshot::parse(&index_bytes).expect("parse the index snapshot");
    let container = Container::open(&root).expect("open the container read-only");
    replay_log(&mut snapshot, &index_path, &container);

    let mut ends: BTreeMap<String, usize> = BTreeMap::new();
    let mut unbalanced: Vec<(u64, usize)> = Vec::new();
    let mut scripts: usize = 0;
    let mut ended_containing_a_percent_opcode: usize = 0;
    let mut with_soft_faults: usize = 0;
    for entry in snapshot.entries().iter().filter(|e| !e.tombstone) {
        let Ok(plain) = container.read(entry.id) else {
            continue;
        };
        if ffna_type(&plain).is_none() {
            continue;
        }
        let Ok(script) = SoundScript::from_container(&plain) else {
            continue;
        };
        scripts = scripts.saturating_add(1);
        let (end, faults, _) = run_to_end(&script, 1);
        if faults > 0 {
            with_soft_faults = with_soft_faults.saturating_add(1);
        }
        if let VmEnd::End { depth } = end {
            if depth != 0 {
                unbalanced.push((entry.id.raw(), depth));
            }
            let uses_a_percent_opcode = script.listing().flatten().any(|i| {
                matches!(
                    i.opcode,
                    Opcode::SetPanPct
                        | Opcode::SetVolumePct
                        | Opcode::SetPitchPct
                        | Opcode::EnvPan
                        | Opcode::EnvPitch
                )
            });
            if uses_a_percent_opcode {
                ended_containing_a_percent_opcode =
                    ended_containing_a_percent_opcode.saturating_add(1);
            }
            bump(&mut ends, "End".to_owned());
        } else {
            bump(&mut ends, format!("{end:?}"));
        }
    }

    println!("--- eden.container -> sound scripts, run ---");
    println!("scripts run:               {scripts}");
    println!("  how they ended:          {ends:?}");
    println!("  END, has a percent op:   {ended_containing_a_percent_opcode}");
    println!("  with soft faults:        {with_soft_faults}");
    println!("  END with depth != 0:     {}", unbalanced.len());

    assert!(
        scripts > 0,
        "no script was located; the sweep checked nothing"
    );
    // The floor that makes the prediction able to fail on the defect it is
    // for: scripts that reach END and contain a percent opcode must exist.
    // Containment is read from the op listing, not from execution.
    assert!(
        ended_containing_a_percent_opcode > 0,
        "no script that reached END contains 0x0e-0x10/0x15/0x16, so the \
         census cannot see a wrong stack effect there"
    );
    assert!(
        unbalanced.is_empty(),
        "{} scripts reached END with a non-empty stack (id, depth), first 32: {:?}",
        unbalanced.len(),
        unbalanced.iter().take(32).collect::<Vec<_>>()
    );
}

/// The UI scripts' op listing: the script id, the file id it
/// plays, its `SET_VOLUME_PCT` range (`RAND(lo, hi)`, or one literal), and
/// whether it carries the `RAND(90, 110); SET_PITCH_PCT` pair.
const UI_SCRIPTS: [(u32, u32, (i32, i32), bool); 8] = [
    (175_324, 175_323, (7, 8), true),
    (175_326, 175_325, (10, 11), false),
    (175_328, 175_327, (7, 8), false),
    (175_330, 175_329, (7, 8), true),
    (175_332, 175_331, (4, 5), true),
    (175_334, 175_333, (7, 8), true),
    (175_322, 175_321, (15, 15), false),
    (152_357, 152_356, (40, 60), false),
];

/// The `ui` category every UI script sets.
const UI_CATEGORY: i32 = 0x3000_00CB;

/// `trunc(2000 * log10(p / 100))`, computed here in `f64` from the integer
/// percentage, not by calling the VM.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the percentages here are 4..=60, so the value is about -2800..=-443"
)]
fn millibels_of(percent: i32) -> i32 {
    (2000.0 * (f64::from(percent) / 100.0).log10()).trunc() as i32
}

/// The eight UI scripts, run over many seeds, against a reference written down
/// from their op listing rather than from `vm.rs`.
///
/// Per seed: exactly one voice; its name is pool entry 0 and decodes to the
/// file the table says it plays; the category is `ui`; the volume is
/// `trunc(2000 * log10(p / 100))` for a `p` in the script's range; the pitch
/// is in `0.90..=1.10` when the script sets one and untouched when it does
/// not; and the stack is empty at `END`. Over all seeds, every `p` in the
/// range occurs — a ceiling as well as a floor.
#[test]
#[ignore = "requires a populated eden.container; not present in CI"]
fn the_ui_scripts_play_the_expected_sounds_at_their_volume() {
    const SEEDS: u32 = 512;
    let Some(root) = container_root() else {
        return;
    };
    let container = Container::open(&root).expect("open the container read-only");
    for (script_id, plays, (lo, hi), has_pitch) in UI_SCRIPTS {
        let plain = container
            .read(eden_core::AssetId::from_raw(u64::from(script_id)))
            .unwrap_or_else(|e| panic!("script {script_id} is not in the container: {e}"));
        let script = SoundScript::from_container(&plain)
            .unwrap_or_else(|e| panic!("script {script_id} is not a sound script: {e}"));
        let pool0 = script.strings().first().cloned();
        assert_eq!(
            pool0.as_deref().and_then(decode_encoded_file_id),
            Some(plays),
            "script {script_id}: pool entry 0 names the file it plays"
        );

        let expected: std::collections::BTreeSet<i32> = (lo..=hi).map(millibels_of).collect();
        let mut volumes = std::collections::BTreeSet::new();
        let mut pitches = std::collections::BTreeSet::new();
        for seed in 1..=SEEDS {
            let (end, faults, effects) = run_to_end(&script, seed);
            assert_eq!(
                end,
                VmEnd::End { depth: 0 },
                "script {script_id}, seed {seed}"
            );
            assert_eq!(faults, 0, "script {script_id}, seed {seed}");
            let [Effect::PlaySound(voice)] = effects.as_slice() else {
                panic!("script {script_id}, seed {seed}: expected one voice, got {effects:?}");
            };
            assert_eq!(voice.name, pool0, "script {script_id}");
            assert_eq!(voice.category, UI_CATEGORY, "script {script_id}");
            assert!(
                expected.contains(&voice.volume_millibels),
                "script {script_id}, seed {seed}: {} mB is not trunc(2000 log10(p/100)) \
                 for p in {lo}..={hi} ({expected:?})",
                voice.volume_millibels
            );
            volumes.insert(voice.volume_millibels);
            if has_pitch {
                assert!(
                    (0.90..=1.10).contains(&voice.pitch) && voice.flags & 0x200 != 0,
                    "script {script_id}, seed {seed}: pitch {} flags {:#x}",
                    voice.pitch,
                    voice.flags
                );
                pitches.insert(voice.pitch.to_bits());
            } else {
                assert_eq!(voice.flags & 0x200, 0, "script {script_id}: no pitch set");
            }
        }
        assert_eq!(
            volumes, expected,
            "script {script_id}: every p in range occurs"
        );
        if has_pitch {
            assert_eq!(
                pitches.len(),
                21,
                "script {script_id}: every pitch 90..=110 occurs"
            );
        }
        println!(
            "{script_id}: volumes {volumes:?}, {} distinct pitches",
            pitches.len()
        );
    }
}

/// Where the container is, or `None` with a printed reason.
///
/// `resolve_container_path` appends [`CONTAINER_DIR_NAME`] on the platform
/// default path and does **not** on the `EDEN_DATA_DIR` path, so both are
/// tried rather than assumed.
///
/// # Panics
///
/// If `EDEN_REQUIRE_GAME_DAT=1` and no container was found.
fn container_root() -> Option<PathBuf> {
    let base = match eden_container::resolve_container_path(None) {
        Ok(base) => base,
        Err(e) => {
            announce_skip(&format!("cannot resolve the container location: {e}"));
            return None;
        }
    };
    for candidate in [base.clone(), base.join(CONTAINER_DIR_NAME)] {
        if candidate.join("SUPERBLOCK").is_file() {
            return Some(candidate);
        }
    }
    announce_skip(&format!("no container at {}", base.display()));
    None
}

/// Applies the snapshot's delta log (`NNNNNNNNNN.log` beside its `.idx`) as
/// `Container::open` does, keeping only what the superblock published
/// (`format::log::replay`). The snapshot alone misses every commit since the
/// last checkpoint: a regenerated container has an empty
/// 32-byte `0000000000.idx` and every entry in `0000000000.log`, which read
/// as "no live entry". No log file means nothing to apply.
fn replay_log(snapshot: &mut IndexSnapshot, index_path: &Path, container: &Container) {
    let Ok(log) = fs::read(index_path.with_extension("log")) else {
        return;
    };
    for entry in eden_container::format::log::replay(&log, container.generation()).entries {
        snapshot.apply(entry);
    }
}

/// The lexicographically-largest `index/*.idx`, which is the newest
/// generation: the names are zero-padded generation numbers.
fn newest_index(root: &Path) -> Option<PathBuf> {
    let mut newest: Option<PathBuf> = None;
    for entry in fs::read_dir(root.join("index")).ok()?.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "idx")
            && newest.as_ref().is_none_or(|best| path > *best)
        {
            newest = Some(path);
        }
    }
    newest
}

/// The on-disk audio object, counted rather than parsed: the two `i32`s at
/// **unaligned** offsets 3 and 7 are head and tail **trims**, not loop points.
/// A full decode drops `A` samples from the start and `B` from the end of the
/// PCM; what a streamed play does with the pair is not known.
fn record_amp(census: &mut Census, plain: &[u8]) {
    if plain.len() < 11 || plain.get(..3) != Some(&AMP_MAGIC[..]) {
        return;
    }
    census.amp = census.amp.saturating_add(1);
    if plain.len() >= STREAM_SIZE_GATE {
        census.amp_at_or_above_gate = census.amp_at_or_above_gate.saturating_add(1);
    }
    let a = unaligned_i32(plain, 3);
    let b = unaligned_i32(plain, 7);
    if a != 0 || b != 0 {
        census.amp_with_trims = census.amp_with_trims.saturating_add(1);
    }
}

fn unaligned_i32(bytes: &[u8], at: usize) -> i32 {
    let mut buf = [0u8; 4];
    for (i, slot) in buf.iter_mut().enumerate() {
        *slot = bytes.get(at.saturating_add(i)).copied().unwrap_or(0);
    }
    i32::from_le_bytes(buf)
}

/// Walks one script and records everything the assertions stand on.
fn record_script(
    census: &mut Census,
    script: &SoundScript,
    referenced: &mut std::collections::BTreeSet<u32>,
) {
    let code_len = script.code().len();
    census.bytecode_bytes = census.bytecode_bytes.saturating_add(code_len as u64);
    census.longest_bytecode = census.longest_bytecode.max(code_len);

    census.pool_entries = census
        .pool_entries
        .saturating_add(script.strings().len() as u64);
    if script.strings().is_empty() {
        census.empty_pools = census.empty_pools.saturating_add(1);
    }
    for name in script.strings() {
        bump(&mut census.pool_unit_lengths, name.encode_utf16().count());
        match decode_encoded_file_id(name) {
            Some(id) => {
                census.pool_encoded_ids = census.pool_encoded_ids.saturating_add(1);
                referenced.insert(id);
            }
            None => {
                census.pool_not_encoded_ids = census.pool_not_encoded_ids.saturating_add(1);
            }
        }
    }

    let mut clean = true;
    let mut last_was_terminator = false;
    let mut previous_immediate: Option<u32> = None;
    let mut saw_play_music = false;
    let mut saw_play = false;

    for step in script.listing() {
        match step {
            Ok(instruction) => {
                census.instructions = census.instructions.saturating_add(1);
                bump_u64(&mut census.opcodes, instruction.opcode.to_byte());
                last_was_terminator = instruction.opcode == Opcode::End;

                if matches!(instruction.opcode, Opcode::Play | Opcode::PlayMusic) {
                    saw_play |= instruction.opcode == Opcode::Play;
                    saw_play_music |= instruction.opcode == Opcode::PlayMusic;
                    if let Some(index) = previous_immediate {
                        census.literal_name_indices = census.literal_name_indices.saturating_add(1);
                        let resolves = i32::try_from(index)
                            .ok()
                            .and_then(|i| script.string(i))
                            .is_some();
                        if resolves {
                            census.literal_name_index_resolved =
                                census.literal_name_index_resolved.saturating_add(1);
                        } else {
                            census.literal_name_index_unresolved =
                                census.literal_name_index_unresolved.saturating_add(1);
                        }
                    }
                }
                previous_immediate = match instruction.operand {
                    Operand::Immediate(v) => Some(v),
                    _ => None,
                };
            }
            Err(e) => {
                clean = false;
                bump(&mut census.decode_errors, discriminant(&e));
                break;
            }
        }
    }

    if clean {
        census.walked_clean = census.walked_clean.saturating_add(1);
        if last_was_terminator {
            census.ended_on_terminator = census.ended_on_terminator.saturating_add(1);
        }
    }
    if saw_play_music {
        census.with_play_music = census.with_play_music.saturating_add(1);
    }
    if saw_play {
        census.with_play = census.with_play.saturating_add(1);
    }
}

/// The path-to-id conversion's inverse: `id = n0 + n1*0xff00 - 0xff00ff`, valid iff both
/// characters exceed `0xff`.
fn decode_encoded_file_id(name: &str) -> Option<u32> {
    let units: Vec<u16> = name.encode_utf16().collect();
    let [n0, n1] = units[..] else { return None };
    if n0 <= 0xff || n1 <= 0xff {
        return None;
    }
    // `i64` throughout: the two operands are `u16`, so no term and no
    // intermediate can leave the range, and the arithmetic is checked anyway.
    let id = i64::from(n0)
        .checked_add(i64::from(n1).checked_mul(0xff00)?)?
        .checked_sub(0x00ff_00ff)?;
    u32::try_from(id).ok()
}

/// The first four bytes of an asset, grouped by magic. A magic-byte
/// classification, exact about what the bytes start with and inferential
/// about what the asset is.
fn magic_group(bytes: &[u8]) -> String {
    match bytes {
        [b'A', b'M', b'P', ..] => "AMP".to_owned(),
        [b'f', b'f', b'n', b'a', ..] => "ffna".to_owned(),
        [b'I', b'D', b'3', ..] => "ID3 (mp3)".to_owned(),
        [0xFF, second, ..] if second & 0xE0 == 0xE0 => "mpeg frame sync".to_owned(),
        [b'A', b'T', b'E' | b'T', b'X', ..] => "ATEX/ATTX".to_owned(),
        _ => "other".to_owned(),
    }
}

/// One more sighting of `key`. Saturating rather than `+= 1`, matching
/// `tests/real_model_geometry.rs`: a census counter is not worth a panic.
fn bump<K: Ord>(map: &mut BTreeMap<K, usize>, key: K) {
    let slot = map.entry(key).or_insert(0);
    *slot = slot.saturating_add(1);
}

/// [`bump`] for the `u64`-valued histograms.
fn bump_u64<K: Ord>(map: &mut BTreeMap<K, u64>, key: K) {
    let slot = map.entry(key).or_insert(0);
    *slot = slot.saturating_add(1);
}

fn discriminant(e: &ScriptDecodeError) -> String {
    format!("{e:?}")
        .split_once(' ')
        .map_or_else(|| format!("{e:?}"), |(head, _)| head.to_owned())
}

fn head<K: Ord + Clone + std::fmt::Debug>(map: &BTreeMap<K, usize>, n: usize) -> Vec<(K, usize)> {
    let mut rows: Vec<(K, usize)> = map.iter().map(|(k, v)| (k.clone(), *v)).collect();
    rows.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    rows.truncate(n);
    rows
}

fn print_census(c: &Census, index_path: &Path) {
    println!("--- eden.container -> sound scripts ---");
    println!("index snapshot:            {}", index_path.display());
    println!("live entries swept:        {}", c.live_entries);
    println!("read failed:               {}", c.read_failed);
    println!("`ffna` containers:         {}", c.ffna);
    println!("  by type byte:            {:?}", c.ffna_types);
    println!("  container walk failed:   {}", c.container_walk_failed);
    println!(
        "  chunk-id sets (top 24):  {:?}",
        head(&c.chunk_id_sets, 24)
    );
    println!("1 and 2, not type 8:       {:?}", c.shaped_not_scripts);
    println!("script-shaped (1 and 2):   {}", c.script_shaped);
    println!("  by type byte:            {:?}", c.script_types);
    println!("  walked clean:            {}", c.walked_clean);
    println!("  decode errors:           {:?}", c.decode_errors);
    println!("  ended on the terminator: {}", c.ended_on_terminator);
    println!("  with PLAY:               {}", c.with_play);
    println!("  with PLAY_MUSIC:         {}", c.with_play_music);
    println!("byte-code bytes:           {}", c.bytecode_bytes);
    println!("  longest script:          {}", c.longest_bytecode);
    println!("instructions decoded:      {}", c.instructions);
    println!("  opcode histogram:        {:?}", head_u64(&c.opcodes, 24));
    println!("constant-pool entries:     {}", c.pool_entries);
    println!("  scripts with none:       {}", c.empty_pools);
    println!(
        "  unit lengths:            {:?}",
        head(&c.pool_unit_lengths, 8)
    );
    println!("  decode as file ids:      {}", c.pool_encoded_ids);
    println!("  do not:                  {}", c.pool_not_encoded_ids);
    println!("distinct ids referenced:   {}", c.referenced_ids);
    println!("  present in the archive:  {}", c.referenced_present);
    println!("  absent:                  {}", c.referenced_absent);
    println!(
        "  by leading bytes:        {:?}",
        head(&c.referenced_kinds, 12)
    );
    println!("PUSH_IMM n; PLAY* pairs:   {}", c.literal_name_indices);
    println!(
        "  index resolved:          {}",
        c.literal_name_index_resolved
    );
    println!(
        "  index unresolved:        {}",
        c.literal_name_index_unresolved
    );
    println!("`AMP` assets:              {}", c.amp);
    println!("  at/above the size gate:  {}", c.amp_at_or_above_gate);
    println!("  with head/tail trims:    {}", c.amp_with_trims);
}

fn head_u64<K: Ord + Clone + std::fmt::Debug>(map: &BTreeMap<K, u64>, n: usize) -> Vec<(K, u64)> {
    let mut rows: Vec<(K, u64)> = map.iter().map(|(k, v)| (k.clone(), *v)).collect();
    rows.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    rows.truncate(n);
    rows
}
