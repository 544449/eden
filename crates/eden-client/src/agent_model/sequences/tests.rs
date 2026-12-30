//! State-to-sequence resolution and the per-agent clock, on synthetic
//! skeletons.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "test fixtures over literal bytes"
)]

use eden_assets::model::Skeleton;

use super::{
    AgentAnimator, AnimationSet, AnimationTables, AnimationTablesError, DEFAULT_WIELD, IDLE,
    OWN_SLOT_ONLY, SEQUENCE_FALLBACKS, SequenceFallbacks, SequenceFallbacksError, SequenceRun,
    resolve_state, slot_sequence_id,
};
use crate::agent_model::tests::{seq_chunk, seq_record};
use crate::world::{CharAnimation, Posture, movement_animation};

const IDLE_HASH: u32 = 0x33E4_6F23;
const RUN_HASH: u32 = 0x365B_EA51;
const WALK_HASH: u32 = 0x365B_E353;
/// States `0x1f` / `0x20` / 18 / 61's primary hashes.
const TURN_CCW_HASH: u32 = 0x36FF_1A97;
const TURN_CW_HASH: u32 = 0x304F_EF10;
const STATE_18_HASH: u32 = 0x3374_28C9;
const STATE_61_HASH: u32 = 0x3021_3BC4;
/// Rows from `(hash, attempt 1, attempt 2)` and a zero fourth word.
fn entries(rows: &[(u32, u32, u32)]) -> Vec<[u32; 4]> {
    rows.iter().map(|&(h, a, b)| [h, a, b, 0]).collect()
}

/// The fixture's fallbacks: the client's rows ([`SEQUENCE_FALLBACKS`]) of
/// the turns, state 18 and state 61, less their model-level word.
fn fallback_rows() -> Vec<(u32, u32, u32)> {
    [TURN_CCW_HASH, TURN_CW_HASH, STATE_18_HASH, STATE_61_HASH]
        .iter()
        .map(|&hash| {
            let [h, a, b, _] = *SEQUENCE_FALLBACKS
                .iter()
                .find(|row| row[0] == hash)
                .expect("a client row");
            (h, a, b)
        })
        .collect()
}

fn fallbacks() -> SequenceFallbacks {
    SequenceFallbacks::from_rows(&entries(&fallback_rows())).expect("distinct keys")
}

/// Slot indices: wield records 0, 1, 2, 3, 4, 6 (in the client's table the
/// slots `'u'`, `'s'`, `'w'`, `'h'`, `'b'`, `'p'`).
const U: u8 = 0;
const S: u8 = 1;
const W: u8 = 2;
const H: u8 = 3;
const B: u8 = 4;
const P: u8 = 6;
/// The wields a table holds.
const WIELDS: u8 = 12;
/// The states a descriptor table holds.
const STATES: usize = 63;
/// States the fixture gives hashes: walk, 18, run, 30, the turns, 61.
const WALK: u8 = 17;
const STATE_18: u8 = 18;
const RUN: u8 = 24;
const STATE_30: u8 = 30;
const TURN_CCW: u8 = 31;
const TURN_CW: u8 = 32;
const STATE_61: u8 = 61;
/// State 30's two hashes (its fallback hash is the only one a fixture state
/// carries).
const STATE_30_PRIMARY: u32 = 0x365B_F223;
const STATE_30_FALLBACK: u32 = 0x3731_6AC3;

/// Eden's own wield records (the client's come from the game executable): character
/// `'A' + 4w` (four apart, so the formula's `−1`/`−2` adjustments never
/// make two slots' ids meet), and the slots `w, w+3, w+4, w+1, w+5, w+7,
/// w+8, w+9` (mod 12) — so wield 0 tries `'h'` (3) before `'b'` (4), and
/// leaves `'w'` (2) and `'p'` (6) to the rest, lowest first.
fn wield_records() -> Vec<[u32; 9]> {
    /// The characters' spacing.
    const APART: u8 = 4;
    let mut out = Vec::new();
    for w in 0..WIELDS {
        let c = b'A'.wrapping_add(w.wrapping_mul(APART));
        let mut record = [u32::from(c); 9];
        for (to, step) in record[1..].iter_mut().zip([0_u8, 3, 4, 1, 5, 7, 8, 9]) {
            *to = u32::from(w.wrapping_add(step).checked_rem(WIELDS).unwrap_or(0));
        }
        out.push(record);
    }
    out
}

/// Descriptors for [`STATES`] states: `(primary, fallback)` where given,
/// none elsewhere.
fn descriptors(rows: &[(u8, u32, u32)]) -> Vec<[u32; 8]> {
    (0..STATES)
        .map(|state| {
            let (primary, fallback) = rows
                .iter()
                .find(|(s, ..)| usize::from(*s) == state)
                .map_or((u32::MAX, u32::MAX), |&(_, p, f)| (p, f));
            let (priority, held, behaviour) = fixture_words(state);
            [primary, fallback, priority, 0, held, 0, 0, behaviour]
        })
        .collect()
}

/// The fixture's priority, held flags and behaviour per state, shaped like
/// the client's: idle 0, every movement
/// and turn state 64 holding flag 8, an attack-like [`STATE_61`] 1280,
/// one-shot.
fn fixture_words(state: usize) -> (u32, u32, u32) {
    match u8::try_from(state).unwrap_or(u8::MAX) {
        WALK..=TURN_CW => (MOVING_PRIO, super::AGENT_FLAG_STATIONARY_ARM, 0),
        STATE_61 => (ATTACK_PRIO, 0, eden_assets::model::SEQUENCE_FLAG_ONE_SHOT),
        _ => (0, 0, 0),
    }
}

/// The movement states' priority, and one above every locomotion state.
const MOVING_PRIO: u32 = 64;
const ATTACK_PRIO: u32 = 1280;

/// The fixture's states.
fn state_rows() -> Vec<(u8, u32, u32)> {
    vec![
        (IDLE, IDLE_HASH, u32::MAX),
        (WALK, WALK_HASH, u32::MAX),
        (STATE_18, STATE_18_HASH, u32::MAX),
        (RUN, RUN_HASH, u32::MAX),
        (STATE_30, STATE_30_PRIMARY, STATE_30_FALLBACK),
        (TURN_CCW, TURN_CCW_HASH, u32::MAX),
        (TURN_CW, TURN_CW_HASH, u32::MAX),
        (STATE_61, STATE_61_HASH, u32::MAX),
    ]
}

/// The fixture tables, with `fallback_rows`.
fn tables_with(fallback_rows: &[(u32, u32, u32)]) -> AnimationTables {
    AnimationTables::from_parts(
        &entries(fallback_rows),
        &descriptors(&state_rows()),
        &wield_records(),
    )
    .expect("whole records")
}

/// The fixture tables: [`fallbacks`]' entries.
fn tables() -> AnimationTables {
    tables_with(&fallback_rows())
}

/// The fixture tables without fallback entries: attempt 0 only.
fn bare_tables() -> AnimationTables {
    tables_with(&[])
}

fn id(hash: u32, slot: u8) -> u32 {
    tables()
        .sequence_id(hash, slot)
        .expect("a slot in the table")
}

/// **THE CLIENT'S FORMULA REPRODUCES RETAIL SEQUENCE IDS** from file 15018
/// (`survey.rs`), with each slot's character as the client's wield table
/// holds it: idle `'u'` and `'b'`, run `'u'`, walk `'s'`. Fails on a wrong
/// constant (`0xDFFFF9F`: every id off by `0x2E000000`), a wrong slot
/// adjustment, a wrong character.
#[test]
fn the_formula_reproduces_retail_sequence_ids() {
    let id = |hash, slot, c| slot_sequence_id(hash, slot, c);
    assert_eq!(id(IDLE_HASH, U, b'u'), 0x8985_FC38);
    assert_eq!(id(IDLE_HASH, B, b'b'), 0x8985_FC26);
    assert_eq!(id(RUN_HASH, U, b'u'), 0xC242_0D5A);
    assert_eq!(id(WALK_HASH, S, b's'), 0xC241_6C86);
    // Slot 'w' takes both adjustment terms (bit 2 of 0x4e7, and slot 2):
    // 0x77 - 2 against 'u''s 0x75 - 1. Retail: run 'w' is 0x7F6FAA23 beside
    // run-back 'u' 0x7F6FAA22 (file 15018).
    assert_eq!(id(IDLE_HASH, W, b'w'), id(IDLE_HASH, U, b'u') + 1);
    assert_eq!(id(STATE_18_HASH, W, b'w'), 0x7F6F_AA23);
    assert_eq!(
        tables().sequence_id(IDLE_HASH, WIELDS),
        None,
        "past the table"
    );
}

/// A skeleton sorted by id: two idle variants, one run, walk in another file.
fn fixture() -> Vec<u8> {
    skeleton_of(&[
        (0, id(IDLE_HASH, U), 1000, 2000),
        (0, id(IDLE_HASH, U), 3000, 4000),
        (0, id(RUN_HASH, U), 5000, 6000),
        (9, id(WALK_HASH, U), 100, 200),
    ])
}

fn skeleton_of(rows: &[(u8, u32, i32, i32)]) -> Vec<u8> {
    let mut rows = rows.to_vec();
    rows.sort_by_key(|r| r.1);
    seq_chunk(
        &rows
            .into_iter()
            .map(|(f, id, s, e)| seq_record(f, id, s, e))
            .collect::<Vec<_>>(),
    )
}

#[test]
fn a_state_resolves_to_its_run_of_variants() {
    let bytes = fixture();
    let skeleton = Skeleton::parse(&bytes).expect("fixture parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables());
    let idle = set.run(IDLE).expect("idle resolves");
    assert_eq!(idle.variants, 2);
    let run = set.run(24).expect("run");
    assert_eq!(run.variants, 1);
    assert!(set.run(17).is_some());
    // State 18 has no sequence of its own; its fallback (attempt 1) is walk.
    assert_eq!(set.run(18), set.run(17));
    // State 61's chain (`0x30213BC4` → `0x3001EFF5`) has nothing here.
    assert!(set.run(61).is_none());
    // Another wield falls through its own row to slot 'u'.
    let other = AnimationSet::resolve(&skeleton, B, &tables());
    assert_eq!(other.run(IDLE), Some(idle));
}

/// **THE WIELD'S ROW, THEN THE REST LOWEST FIRST** (the animation table init, the
/// wield table's rows and the `mask & -mask` sweep). Idle authored for `'h'`,
/// `'b'`, `'w'` and `'p'` only: wield 0 (`u s d t h b c r`) takes `'h'`
/// before `'b'`; wield 4 takes its own `'b'`; with `'h'` and `'b'` gone,
/// wield 0 falls to the slots outside its row, `'w'` (2) before `'p'` (6).
/// Fails on a fixed character order in place of the row (`'w'` first); the rest
/// swept highest first; the row ignored.
#[test]
fn slots_are_tried_in_the_wields_row_then_the_rest() {
    let only = |slots: &[u8]| {
        let rows: Vec<(u8, u32, i32, i32)> = (0_i32..)
            .zip(slots)
            .map(|(k, &s)| (0, id(IDLE_HASH, s), k * 100, k * 100 + 50))
            .collect();
        skeleton_of(&rows)
    };
    let picked = |bytes: &[u8], wield: u8| {
        let skeleton = Skeleton::parse(bytes).expect("fixture parses");
        let run = AnimationSet::resolve(&skeleton, wield, &tables())
            .run(IDLE)
            .expect("idle resolves");
        skeleton
            .sequence(run.base)
            .map(eden_assets::model::Sequence::id)
    };
    let four = only(&[H, B, W, P]);
    assert_eq!(picked(&four, DEFAULT_WIELD), Some(id(IDLE_HASH, H)));
    assert_eq!(picked(&four, B), Some(id(IDLE_HASH, B)));
    let outside = only(&[W, P]);
    assert_eq!(picked(&outside, DEFAULT_WIELD), Some(id(IDLE_HASH, W)));
}

#[test]
fn an_empty_or_truncated_table_resolves_nothing() {
    let bytes = seq_chunk(&[]);
    if let Ok(skeleton) = Skeleton::parse(&bytes) {
        assert!(AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables()).is_empty());
    }
    let mut cut = fixture();
    cut.truncate(cut.len() - 5);
    if let Ok(skeleton) = Skeleton::parse(&cut) {
        // Whatever the parser salvages, nothing past the cut resolves.
        assert!(AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables()).len() <= 2);
    }
}

/// The state the world's selector gives an agent facing `+y` moving along
/// it at `speed` (`crate::world::movement_animation`), idle when still.
fn posture(speed: f32) -> CharAnimation {
    movement_animation([0.0, 1.0], [0.0, speed], Posture::default()).unwrap_or(IDLE)
}

/// **SPEED PICKS THE SEQUENCE AND THE CLOCK ADVANCES WITH TIME.** Standing
/// plays an idle variant, running at 288 plays the run sequence from its
/// start, and its tick advances by `dt` in 10 µs ticks.
#[test]
fn speed_selects_idle_or_run_and_the_phase_advances() {
    let bytes = fixture();
    let skeleton = Skeleton::parse(&bytes).expect("fixture parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables());
    let run = set.run(24).unwrap();
    let mut anim = AgentAnimator::new(0);

    anim.update(&set, &skeleton, posture(0.0), 0.0);
    assert_eq!(anim.state(), Some(IDLE));
    let idle_seq = anim.sequence().expect("an idle variant plays");
    assert_ne!(idle_seq, run.base);

    anim.update(&set, &skeleton, posture(288.0), 0.0);
    assert_eq!(anim.state(), Some(24));
    assert_eq!(anim.sequence(), Some(run.base));
    assert_eq!(anim.tick(), Some(5000));
    // 2^-7 s: exact in f32, 781.25 ticks, truncated as the client does.
    anim.update(&set, &skeleton, posture(288.0), 0.007_812_5);
    assert_eq!(anim.tick(), Some(5781));

    // A full second loops inside [5000, 6000).
    anim.update(&set, &skeleton, posture(288.0), 1.0);
    let t = anim.tick().unwrap();
    assert!((5000..6000).contains(&t), "{t}");
}

/// An animator whose clock ran for 36 hours still fires a queued footstep: at
/// 2^17 s a 150 fps frame no longer moves an f32 clock. Started again from
/// zero, it fires within its 0.05 s.
#[test]
fn a_footstep_still_fires_after_a_day_and_a_half() {
    const FRAME: f32 = 1.0 / 150.0;
    const LONG_AGO: f32 = 131_072.0;
    // One idle 10 s long: no wrap, so no install, in the frames below.
    let bytes = skeleton_of(&[(0, id(IDLE_HASH, U), 0, 1_000_000)]);
    let skeleton = Skeleton::parse(&bytes).expect("fixture parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables());
    let mut anim = AgentAnimator::new(0);
    anim.update(&set, &skeleton, posture(0.0), 0.0);
    anim.now = LONG_AGO;
    anim.pending.push((LONG_AGO + 0.05, 1));
    let frame = (1..=100)
        .find(|_| {
            anim.update(&set, &skeleton, posture(0.0), FRAME);
            anim.footsteps() == [1]
        })
        .expect("it fires");
    assert!((7..=9).contains(&frame), "{frame}");
}

/// A walk stopped and started again every few frames, as when bumping into
/// someone, leaves no steps of the walks it broke off; one due before the
/// change still falls. **Fails if** a replaced animation keeps its queue.
#[test]
fn a_replaced_animation_drops_the_steps_it_had_left() {
    const FRAME: f32 = 1.0 / 128.0;
    let bytes = fixture();
    let skeleton = Skeleton::parse(&bytes).expect("fixture parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables());
    let mut anim = AgentAnimator::new(0);
    let mut fired = Vec::new();
    for _ in 0..20 {
        for speed in [288.0, 0.0] {
            anim.update(&set, &skeleton, posture(speed), FRAME);
            fired.extend_from_slice(anim.footsteps());
            anim.pending.push((anim.now + 0.1, 1));
        }
    }
    assert_eq!(anim.pending.len(), 1, "the last animation's own");
    assert_eq!(fired.len(), 0);
    anim.pending.push((anim.now, 0));
    anim.update(&set, &skeleton, posture(288.0), FRAME);
    assert_eq!(anim.footsteps(), [0]);
    assert_eq!(anim.pending, []);
}

/// Walk (state 17) lives in another animation file: the idle sequence plays
/// instead, and the substitution is counted.
#[test]
fn a_non_local_state_plays_idle_and_is_counted() {
    let bytes = fixture();
    let skeleton = Skeleton::parse(&bytes).expect("fixture parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables());
    let mut anim = AgentAnimator::new(0);
    anim.update(&set, &skeleton, posture(100.0), 0.0);
    assert_eq!(anim.state(), Some(17));
    let idle = set.run(IDLE).unwrap();
    let seq = anim.sequence().unwrap();
    assert!((idle.base..idle.base + idle.variants).contains(&seq));
    assert_eq!(anim.substituted(), 1);
}

/// Idle re-rolls its variant when it wraps; the seed spreads agents.
#[test]
fn idle_rerolls_its_variant_on_each_loop() {
    let bytes = fixture();
    let skeleton = Skeleton::parse(&bytes).expect("fixture parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables());
    let SequenceRun { base, .. } = set.run(IDLE).unwrap();
    let mut a = AgentAnimator::new(0);
    let mut b = AgentAnimator::new(1);
    a.update(&set, &skeleton, posture(0.0), 0.0);
    b.update(&set, &skeleton, posture(0.0), 0.0);
    assert_eq!(a.sequence(), Some(base));
    assert_eq!(b.sequence(), Some(base + 1));
    // 1000-tick windows: a 5 ms step stays inside, a 10 ms one crosses.
    a.update(&set, &skeleton, posture(0.0), 0.005);
    assert_eq!(a.sequence(), Some(base), "no wrap, no re-roll");
    a.update(&set, &skeleton, posture(0.0), 0.01);
    assert_eq!(
        a.sequence(),
        Some(base + 1),
        "the wrap re-rolled the variant"
    );
}

/// The standing turn states through a table like the client's (attempt 1
/// the other turn, attempt 2 idle): a model with neither turn (NPC 270415)
/// turns playing its idle, not sequence 0; one with only the clockwise turn
/// plays it both ways. Without a table (no game executable): attempt 0 only, no run.
///
/// Fails when attempts 1-2 are not tried: no run for `0x1f`.
#[test]
fn a_model_without_the_turn_states_turns_in_its_idle() {
    use crate::agent_model::facing::{TURN_CCW_STATE, TURN_CW_STATE};
    let table = fallbacks();
    assert_eq!(table.get(TURN_CCW_HASH, 0), Some(TURN_CCW_HASH));
    assert_eq!(table.get(TURN_CCW_HASH, 1), Some(TURN_CW_HASH));
    assert_eq!(table.get(TURN_CCW_HASH, 2), Some(IDLE_HASH));
    assert_eq!(table.get(STATE_18_HASH, 2), None, "a -1 word");
    assert_eq!(table.get(7, 1), None, "not in the table");
    assert_eq!(table.get(TURN_CCW_HASH, 3), None, "past SEQ_FALLBACKS");
    assert_eq!(SequenceFallbacks::default().get(TURN_CCW_HASH, 1), None);
    let bytes = fixture();
    let skeleton = Skeleton::parse(&bytes).expect("fixture parses");
    let bare = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &bare_tables());
    assert_eq!(bare.run(TURN_CCW_STATE), None, "attempt 0 only");

    let bytes = fixture();
    let skeleton = Skeleton::parse(&bytes).expect("fixture parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables());
    let idle = set.run(IDLE);
    assert!(idle.is_some());
    assert_eq!(set.run(TURN_CCW_STATE), idle);
    assert_eq!(set.run(TURN_CW_STATE), idle);
    let mut anim = AgentAnimator::new(0);
    anim.update(&set, &skeleton, TURN_CCW_STATE, 0.0);
    let seq = anim.sequence().expect("a sequence plays");
    let run = idle.expect("idle");
    assert!((run.base..run.base + run.variants).contains(&seq), "{seq}");

    let cw_only = skeleton_of(&[(0, id(TURN_CW_HASH, U), 0, 100)]);
    let skeleton = Skeleton::parse(&cw_only).expect("parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables());
    assert_eq!(set.run(TURN_CCW_STATE), set.run(TURN_CW_STATE));
    assert!(set.run(TURN_CCW_STATE).is_some());
}

/// The rows decode; a `-1` key (the client's empty slot) and a repeated
/// key are refused.
#[test]
fn the_table_decodes_rows_with_distinct_keys() {
    let table = fallbacks();
    assert_eq!(table.len(), 4);
    for (rows, index) in [
        (vec![(u32::MAX, IDLE_HASH, u32::MAX)], 0),
        (
            vec![
                (IDLE_HASH, RUN_HASH, u32::MAX),
                (IDLE_HASH, WALK_HASH, u32::MAX),
            ],
            1,
        ),
    ] {
        assert!(
            matches!(
                SequenceFallbacks::from_rows(&entries(&rows)),
                Err(SequenceFallbacksError::Key { index: i, .. }) if i == index
            ),
            "{rows:?}"
        );
    }
    assert!(SequenceFallbacks::from_rows(&[]).expect("none").is_empty());
}

/// **THE MODEL-LEVEL FALLBACK KEYS**: an entry whose word 3 is not `-1` is
/// keyed under `"bhwsutpd\0"` — in the eight lettered slots exactly the agents'
/// id for that character's slot (`slot_sequence_id`, the wield table's `'u'` 0,
/// `'s'` 1, `'w'` 2, `'h'` 3, `'b'` 4, `'t'` 5, `'p'` 6, `'d'` 9), plus `h·0x17
/// − 0x20000061` for the terminator — each answering word 3; an entry with word
/// 3 `-1` adds none.
///
/// Fails when `k == 2`'s extra one is dropped (the `'w'` key misses) or the
/// terminator is skipped (8 slots).
#[test]
fn the_model_level_fallback_keys_every_slot_character() {
    const HASH: u32 = 0x3376_d75a;
    const FALLBACK: u32 = 0x9f04_883f;
    let rows = [
        [HASH, u32::MAX, u32::MAX, FALLBACK],
        [RUN_HASH, 1, 2, u32::MAX],
    ];
    let table = SequenceFallbacks::from_rows(&rows).expect("two entries");
    for (slot, c) in [
        (0, b'u'),
        (1, b's'),
        (2, b'w'),
        (3, b'h'),
        (4, b'b'),
        (5, b't'),
        (6, b'p'),
        (9, b'd'),
    ] {
        let id = slot_sequence_id(HASH, slot, c);
        assert_eq!(table.model_fallback(id), Some(FALLBACK), "slot {slot}");
    }
    let terminator = HASH.wrapping_mul(0x17).wrapping_sub(0x2000_0061);
    assert_eq!(table.model_fallback(terminator), Some(FALLBACK));
    // 'r' (slot 7) is not one of the nine.
    assert_eq!(table.model_fallback(slot_sequence_id(HASH, 7, b'r')), None);
    assert_eq!(
        table.model_fallback(slot_sequence_id(RUN_HASH, 0, b'u')),
        None,
        "word 3 -1: no key"
    );
}

/// State 44's first attempt tries its own slot only, the later
/// attempts every slot. Its sequence in slot `'b'` only: attempt 0 skips
/// it, attempt 1's hash (in `'b'` too) resolves.
///
/// Fails with the own-slot rule on every attempt (nothing resolves) or on none
/// (attempt 0 takes the first hash's `'b'`).
#[test]
fn state_44_tries_its_own_slot_only_on_the_first_attempt() {
    const FIRST: u32 = 0x3100_0044;
    const SECOND: u32 = 0x3200_0044;
    let table = tables_with(&[(FIRST, SECOND, u32::MAX)]);
    let bytes = skeleton_of(&[(0, id(FIRST, B), 0, 100), (0, id(SECOND, B), 200, 300)]);
    let skeleton = Skeleton::parse(&bytes).expect("parses");
    let eden_assets::model::SequenceTable::Decoded(sequences) = skeleton.sequence_table() else {
        panic!("decoded");
    };
    let run = resolve_state(
        sequences,
        OWN_SLOT_ONLY,
        [FIRST, u32::MAX],
        DEFAULT_WIELD,
        &table,
    )
    .expect("attempt 1 in 'b'");
    assert_eq!(
        skeleton
            .sequence(run.base)
            .map(eden_assets::model::Sequence::id),
        Some(id(SECOND, B))
    );
}

/// The primary hash is tried, all its attempts, before the
/// state's fallback hash. State 30 (primary `0x365BF223`, fallback
/// `0x37316AC3`) with both sequences: the primary's plays.
///
/// Fails when the fallback hash goes first: its sequence plays.
#[test]
fn the_primary_hash_wins_over_the_states_fallback_hash() {
    const PRIMARY: u32 = 0x365B_F223;
    const FALLBACK: u32 = 0x3731_6AC3;
    let bytes = skeleton_of(&[(0, id(PRIMARY, U), 0, 100), (0, id(FALLBACK, U), 200, 300)]);
    let skeleton = Skeleton::parse(&bytes).expect("parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables());
    let run = set.run(30).expect("state 30");
    assert_eq!(
        skeleton
            .sequence(run.base)
            .map(eden_assets::model::Sequence::id),
        Some(id(PRIMARY, U))
    );
}

/// The client's table decodes whole: 57 rows with distinct keys, the
/// standing turns falling to each other then idle, `0x33E48DF5` to
/// `0x33E48D3C` then idle, state 18 to walk then none; 37 rows carry the
/// model-level word, nine keys each. Catches a repeated or `-1` key (`client()`
/// would be empty) and a row's words out of place.
#[test]
fn the_clients_table_decodes_whole() {
    const STATE_0_HASH: u32 = 0x33E4_8DF5;
    const STATE_1_HASH: u32 = 0x33E4_8D3C;
    assert!(SequenceFallbacks::from_rows(&SEQUENCE_FALLBACKS).is_ok());
    let table = SequenceFallbacks::client();
    assert_eq!(table.len(), 57);
    assert_eq!(table.get(TURN_CCW_HASH, 1), Some(TURN_CW_HASH));
    assert_eq!(table.get(TURN_CCW_HASH, 2), Some(IDLE_HASH));
    assert_eq!(table.get(TURN_CW_HASH, 1), Some(TURN_CCW_HASH));
    assert_eq!(table.get(STATE_0_HASH, 1), Some(STATE_1_HASH));
    assert_eq!(table.get(STATE_0_HASH, 2), Some(IDLE_HASH));
    assert_eq!(table.get(STATE_18_HASH, 1), Some(WALK_HASH));
    assert_eq!(table.get(STATE_18_HASH, 2), None);
    let with_model = SEQUENCE_FALLBACKS
        .iter()
        .filter(|row| row[3] != u32::MAX)
        .count();
    assert_eq!(with_model, 37);
    assert_eq!(table.model.len(), 37 * 9);
}

/// Without tables no state resolves, and a model plays sequence 0.
///
/// Fails when the default table holds states: idle resolves.
#[test]
fn without_tables_nothing_resolves() {
    let bytes = fixture();
    let skeleton = Skeleton::parse(&bytes).expect("fixture parses");
    let none = AnimationTables::default();
    assert_eq!(none.state_count(), 0);
    assert!(AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &none).is_empty());
    assert_eq!(none.sequence_id(IDLE_HASH, U), None);
    assert!(
        AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables())
            .run(IDLE)
            .is_some()
    );
}

/// The parts decode; a slot past the wields is refused.
#[test]
fn the_tables_decode_slots_in_range() {
    let fallbacks = entries(&fallback_rows());
    let wields = wield_records();
    let decoded = AnimationTables::from_parts(&fallbacks, &descriptors(&state_rows()), &wields)
        .expect("whole records");
    assert_eq!(decoded.state_count(), STATES);
    assert_eq!(decoded.wield_count(), usize::from(WIELDS));
    let mut past = wields;
    // Wield 5's third slot: one past the table.
    past[5][3] = u32::from(WIELDS);
    assert!(matches!(
        AnimationTables::from_parts(&fallbacks, &descriptors(&[]), &past),
        Err(AnimationTablesError::Wields { index: 5 })
    ));
}

/// The client's tables decode whole: 63 states, 12 wields, and the retail
/// sequence ids come out of them as out of
/// [`the_formula_reproduces_retail_sequence_ids`]'s characters; the
/// priority gate's words. Catches a wield's character or order out of place,
/// and a descriptor's words shifted.
#[test]
fn the_clients_animation_tables_decode_whole() {
    let tables = AnimationTables::client();
    assert_eq!(tables.wield_count(), 12);
    assert_eq!(tables.state_count(), STATES);
    assert_eq!(tables.sequence_id(IDLE_HASH, U), Some(0x8985_FC38));
    assert_eq!(tables.sequence_id(IDLE_HASH, B), Some(0x8985_FC26));
    assert_eq!(tables.sequence_id(WALK_HASH, S), Some(0xC241_6C86));
    assert_eq!(tables.sequence_id(STATE_18_HASH, W), Some(0x7F6F_AA23));
    assert_eq!(tables.fallbacks().get(TURN_CCW_HASH, 1), Some(TURN_CW_HASH));
    // The priority gate's words: idle 0,
    // every movement and turn state 64 holding flag 8, state 61 1280.
    let d = |s| *tables.descriptor(s).expect("a retail state");
    assert_eq!((d(IDLE).priority, d(IDLE).held), (0, 0));
    for s in WALK..=TURN_CW {
        assert_eq!(
            (d(s).priority, d(s).held),
            (MOVING_PRIO, super::AGENT_FLAG_STATIONARY_ARM),
            "state {s}"
        );
    }
    assert_eq!(d(STATE_61).priority, ATTACK_PRIO);
}

/// The fixture skeleton's run and idle, the tables' descriptors behind them.
fn gated() -> (Vec<u8>, AnimationTables) {
    (fixture(), tables())
}

/// **THE PRIORITY GATE** (the character view's advance): a
/// state of higher priority (1280) is not replaced by running (64), and
/// standing does not idle it (it holds no flag 8).
///
/// Fails without the gate: the run replaces it.
#[test]
fn locomotion_never_interrupts_a_higher_priority_state() {
    let (bytes, tables) = gated();
    let skeleton = Skeleton::parse(&bytes).expect("parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables);
    let mut anim = AgentAnimator::new(0);
    anim.update(&set, &skeleton, STATE_61, 0.0);
    anim.select(&set, &skeleton, Some(RUN), 0.0);
    assert_eq!(anim.state(), Some(STATE_61));
    anim.select(&set, &skeleton, None, 0.0);
    assert_eq!(anim.state(), Some(STATE_61));
}

/// Running holds agent flag 8, so stopping idles at once (the stationary
/// arm) and clears it; standing on, idle is not set again. Idle → run and
/// run ↔ turn (equal priorities) switch.
///
/// Fails when the stationary arm skips the flag test, or the agent-flags step
/// does not clear the flag: idle reinstalls every frame.
#[test]
fn stopping_idles_once_through_the_held_flag() {
    let (bytes, tables) = gated();
    let skeleton = Skeleton::parse(&bytes).expect("parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables);
    let mut anim = AgentAnimator::new(0);
    anim.select(&set, &skeleton, None, 0.0);
    assert_eq!(anim.state(), Some(IDLE), "the first frame installs");
    assert_eq!(anim.agent_flags() & super::AGENT_FLAG_STATIONARY_ARM, 0);
    anim.select(&set, &skeleton, Some(RUN), 0.0);
    assert_eq!(anim.state(), Some(RUN));
    assert_ne!(anim.agent_flags() & super::AGENT_FLAG_STATIONARY_ARM, 0);
    anim.select(&set, &skeleton, Some(TURN_CCW), 0.0);
    assert_eq!(anim.state(), Some(TURN_CCW), "equal priority switches");
    anim.select(&set, &skeleton, None, 0.0);
    assert_eq!(anim.state(), Some(IDLE));
    assert_eq!(anim.agent_flags() & super::AGENT_FLAG_STATIONARY_ARM, 0);
    let (seq, tick) = (anim.sequence(), anim.tick());
    anim.select(&set, &skeleton, None, 0.0);
    assert_eq!(
        (anim.sequence(), anim.tick()),
        (seq, tick),
        "not re-installed"
    );
}

/// The first install cuts (a model never drawn); a later change cross-fades
/// from the clip playing: the run at weight `1 − dt/0.2` after one frame.
///
/// Fails when every install is instant: no blend.
#[test]
fn a_state_change_cross_fades_from_the_playing_clip() {
    /// 4 ms, 400 ticks: `1 − 400/20000 = 0.98` of the outgoing clip.
    const DT: f32 = 0.004;
    const DT_TICKS: i32 = 400;
    let (bytes, tables) = gated();
    let skeleton = Skeleton::parse(&bytes).expect("parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables);
    let run = set.run(RUN).unwrap();
    let mut anim = AgentAnimator::new(0);
    anim.select(&set, &skeleton, Some(RUN), DT);
    assert_eq!(anim.blend(), None, "the first install cuts");
    let run_tick = anim.tick().unwrap();
    anim.select(&set, &skeleton, None, DT);
    assert_eq!(anim.state(), Some(IDLE));
    let (old_tick, w) = anim.blend().expect("the run fades out");
    #[allow(clippy::cast_precision_loss, reason = "a small tick count")]
    let want = 1.0_f32 - (DT_TICKS as f32) / (super::super::crossfade::CROSSFADE_TICKS as f32);
    assert_eq!(w.to_bits(), want.to_bits());
    assert_eq!(old_tick, run_tick + DT_TICKS, "the outgoing clock moved on");
    let run_seq = skeleton.sequence(run.base).unwrap();
    assert!((run_seq.start()..run_seq.end()).contains(&old_tick));
}

/// No state resolves: sequence 0 plays, the sequence lookup's failure answer.
#[test]
fn an_unresolved_state_plays_sequence_zero() {
    let bytes = seq_chunk(&[seq_record(0, 7, 0, 100)]);
    let skeleton = Skeleton::parse(&bytes).expect("parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables());
    assert!(set.is_empty());
    let mut anim = AgentAnimator::new(0);
    anim.update(&set, &skeleton, posture(288.0), 0.0);
    assert_eq!(anim.sequence(), Some(0));
}

// The install bookkeeping.

/// One state's descriptor words: `(priority, held, set, keep, behaviour)`.
type Words = (u32, u32, u32, u32, u32);

/// Descriptors for the first `count` states over `rows`' hashes, each
/// state's words from `words`.
fn descriptors_by(
    count: usize,
    rows: &[(u8, u32, u32)],
    words: impl Fn(u8) -> Words,
) -> Vec<[u32; 8]> {
    (0..count)
        .filter_map(|s| u8::try_from(s).ok())
        .map(|state| {
            let (primary, fallback) = rows
                .iter()
                .find(|(s, ..)| *s == state)
                .map_or((u32::MAX, u32::MAX), |&(_, p, f)| (p, f));
            let (priority, held, set, keep, behaviour) = words(state);
            [primary, fallback, priority, 0, held, set, keep, behaviour]
        })
        .collect()
}

/// The fixture's words ([`fixture_words`]) with no set or keep flags.
fn plain_words(state: u8) -> Words {
    let (priority, held, behaviour) = fixture_words(usize::from(state));
    (priority, held, 0, 0, behaviour)
}

/// The fixture tables with `extra` states after [`state_rows`], each state's
/// descriptor words from `words`.
fn tables_with_states(extra: &[(u8, u32, u32)], words: impl Fn(u8) -> Words) -> AnimationTables {
    let mut rows = state_rows();
    rows.extend_from_slice(extra);
    AnimationTables::from_parts(
        &entries(&fallback_rows()),
        &descriptors_by(STATES, &rows, words),
        &wield_records(),
    )
    .expect("whole records")
}

/// Walk (17), state 18 (falling back to walk) and state 61 (one-shot,
/// falling back to walk here) all play the one local walk sequence; idle has
/// one variant.
fn shared_walk() -> (Vec<u8>, AnimationTables) {
    let bytes = skeleton_of(&[
        (0, id(IDLE_HASH, U), 1000, 2000),
        (0, id(WALK_HASH, U), 3000, 4000),
    ]);
    let tables = tables_with(&[
        (STATE_18_HASH, WALK_HASH, u32::MAX),
        (STATE_61_HASH, WALK_HASH, u32::MAX),
    ]);
    (bytes, tables)
}

/// 0.5 ms: 50 ticks.
const HALF_MS: f32 = 0.0005;
const HALF_MS_TICKS: i32 = 50;

/// The animation update re-installs the sequence playing only
/// when the last install's state did not loop: walk → state 18 (both looping,
/// one sequence) keeps the clock; a one-shot (61) on that sequence, then walk,
/// restarts it.
///
/// Fails when the skip ignores the loop bit (the one-shot's sequence is not
/// restarted) or the bit is not refreshed (the looping state restarts).
#[test]
fn a_looping_states_sequence_is_not_reinstalled_but_a_one_shots_is() {
    let (bytes, tables) = shared_walk();
    let skeleton = Skeleton::parse(&bytes).expect("parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables);
    assert_eq!(set.run(STATE_18), set.run(WALK));
    assert_eq!(set.run(STATE_61), set.run(WALK));
    let walk_start = 3000;

    let mut looping = AgentAnimator::new(0);
    looping.update(&set, &skeleton, WALK, 0.0);
    looping.update(&set, &skeleton, WALK, HALF_MS);
    assert_ne!(looping.agent_flags() & super::AGENT_FLAG_LOOPING, 0);
    looping.update(&set, &skeleton, STATE_18, 0.0);
    assert_eq!(
        looping.tick(),
        Some(walk_start + HALF_MS_TICKS),
        "not re-installed"
    );
    assert_eq!(looping.blend(), None, "no fade from itself");

    let mut one_shot = AgentAnimator::new(0);
    one_shot.update(&set, &skeleton, STATE_61, 0.0);
    one_shot.update(&set, &skeleton, STATE_61, HALF_MS);
    assert_eq!(one_shot.agent_flags() & super::AGENT_FLAG_LOOPING, 0);
    one_shot.update(&set, &skeleton, WALK, 0.0);
    assert_eq!(
        one_shot.tick(),
        Some(walk_start),
        "re-installed from its start"
    );
}

/// The agent-flags step clears [`super::AGENT_FLAG_KEPT`]
/// on entering a state whose keep word lacks it, and keeps it for one that
/// has it. Run sets `0x20`; the counter-clockwise turn keeps it; idle does
/// not.
///
/// Fails when `0x20` is never cleared.
#[test]
fn a_state_without_the_keep_bit_clears_the_kept_flag() {
    let kept = super::AGENT_FLAG_KEPT;
    let words = |state: u8| match state {
        RUN => (MOVING_PRIO, super::AGENT_FLAG_STATIONARY_ARM, kept, 0, 0),
        TURN_CCW => (MOVING_PRIO, super::AGENT_FLAG_STATIONARY_ARM, 0, kept, 0),
        other => plain_words(other),
    };
    let tables = tables_with_states(&[], words);
    let bytes = fixture();
    let skeleton = Skeleton::parse(&bytes).expect("parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables);
    let mut anim = AgentAnimator::new(0);
    anim.update(&set, &skeleton, IDLE, 0.0);
    assert_eq!(anim.agent_flags() & kept, 0);
    anim.update(&set, &skeleton, RUN, 0.0);
    assert_ne!(anim.agent_flags() & kept, 0, "run sets it");
    anim.update(&set, &skeleton, TURN_CCW, 0.0);
    assert_ne!(anim.agent_flags() & kept, 0, "the turn keeps it");
    anim.update(&set, &skeleton, IDLE, 0.0);
    assert_eq!(anim.agent_flags() & kept, 0, "idle clears it");
}

/// An idle with two variants that wraps re-rolls inside the
/// frame, and that frame already draws the new fade at its start weight:
/// the outgoing variant at `1.0`.
///
/// Fails when the re-roll's fade is not reported this frame: no blend until the
/// next.
#[test]
fn an_idle_reroll_blends_in_the_same_frame() {
    let bytes = fixture();
    let skeleton = Skeleton::parse(&bytes).expect("fixture parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables());
    let mut anim = AgentAnimator::new(0);
    anim.update(&set, &skeleton, IDLE, 0.0);
    let first = anim.sequence();
    // A 10 ms step crosses the 1000-tick variant.
    anim.update(&set, &skeleton, IDLE, 0.01);
    assert_ne!(anim.sequence(), first, "re-rolled");
    let (_, w) = anim.blend().expect("the outgoing variant is drawn now");
    assert_eq!(w.to_bits(), 1.0_f32.to_bits());
}

/// **A LOOPING EMOTE'S RESTART DRAWS THE ENDED CLIP IN ITS FRAME, THEN
/// FADES** (end trigger 13 from the trigger queue, before the next frame's
/// time advance): a one-shot emote state (13) ends in a frame; that frame
/// draws the clip at its end (the outgoing clip at `1.0`), the replay at its
/// start, and the next 0.1 s frame blends at `0.5`.
///
/// Fails when the restart's fade is not reported in its frame: the replay's
/// first tick is drawn alone, then the end pose comes back at 0.5.
#[test]
fn a_looping_emotes_restart_draws_the_ended_clip_then_fades() {
    /// An emote sequence id no state uses.
    const EMOTE_ID: u32 = 0x0123_4567;
    let words = |state: u8| {
        if state == super::EMOTE_LOOP_STATE {
            (0, 0, 0, 0, eden_assets::model::SEQUENCE_FLAG_ONE_SHOT)
        } else {
            plain_words(state)
        }
    };
    let tables = tables_with_states(&[], words);
    let bytes = skeleton_of(&[
        (0, id(IDLE_HASH, U), 1000, 2000),
        (0, EMOTE_ID, 5000, 30_000),
    ]);
    let skeleton = Skeleton::parse(&bytes).expect("parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables);
    let mut anim = AgentAnimator::new(0);
    anim.select(&set, &skeleton, None, 0.0);
    anim.emote(&set, &skeleton, EMOTE_ID, (0, super::EMOTE_FLAG_LOOP));
    let emote = anim.sequence();
    // 0.21 s: the fade in from idle is over; the clip is at 26000.
    anim.select(&set, &skeleton, None, 0.21);
    assert_eq!(anim.blend(), None, "the fade from idle is over");
    // 0.05 s more passes the clip's end: the replay installs.
    anim.select(&set, &skeleton, None, 0.05);
    assert_eq!(anim.state(), Some(super::EMOTE_LOOP_STATE));
    assert_eq!(anim.tick(), Some(5000), "the replay at its start");
    let (_, w) = anim.blend().expect("the ended clip is drawn now");
    assert_eq!(w.to_bits(), 1.0_f32.to_bits());
    assert_eq!(anim.outgoing_sequence(), emote);
    anim.select(&set, &skeleton, None, 0.1);
    let (_, w) = anim.blend().expect("fading");
    assert!((w - 0.5).abs() < 1e-6, "1 - 0.1 / 0.2: {w}");
}

/// With tables holding descriptors for only some
/// states (a shorter table), a change between a described state and an
/// undescribed one is not gated: idle (described) → run (state 24, past a
/// 20-state table) installs.
///
/// Fails when a missing priority shuts the gate.
#[test]
fn a_state_without_a_descriptor_is_not_gated() {
    /// Fewer states than run's number.
    const SHORT_TABLE: usize = 20;
    let tables = AnimationTables::from_parts(
        &entries(&fallback_rows()),
        &descriptors_by(SHORT_TABLE, &state_rows(), plain_words),
        &wield_records(),
    )
    .expect("whole records");
    let bytes = fixture();
    let skeleton = Skeleton::parse(&bytes).expect("parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables);
    assert!(set.descriptor(RUN).is_none() && set.descriptor(IDLE).is_some());
    let mut anim = AgentAnimator::new(0);
    anim.select(&set, &skeleton, None, 0.0);
    assert_eq!(anim.state(), Some(IDLE));
    anim.select(&set, &skeleton, Some(RUN), 0.0);
    assert_eq!(anim.state(), Some(RUN), "ungated");
}

/// **A NEW WIELD RE-INSTALLS A STANDING AGENT'S DEFAULT STATE** in the new
/// wield's set (the view's wield step's tail, states 2 and 3); a walking agent
/// keeps its sequence. Fails when the wield never re-installs, or re-installs
/// every state.
#[test]
fn a_new_wield_reinstalls_a_standing_agents_default_state() {
    let bytes = skeleton_of(&[
        (0, id(IDLE_HASH, U), 1000, 2000),
        (0, id(IDLE_HASH, B), 3000, 4000),
        (0, id(WALK_HASH, U), 5000, 6000),
        (0, id(WALK_HASH, B), 7000, 8000),
    ]);
    let skeleton = Skeleton::parse(&bytes).expect("fixture parses");
    let unarmed = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables());
    let bow = AnimationSet::resolve(&skeleton, B, &tables());
    let bow_idle = bow.run(IDLE).map(|r| r.base);
    assert_ne!(unarmed.run(IDLE).map(|r| r.base), bow_idle);
    assert_ne!(unarmed.run(WALK), bow.run(WALK));
    let mut anim = AgentAnimator::new(0);
    anim.select(&unarmed, &skeleton, None, 0.0);
    anim.wield_changed();
    anim.select(&bow, &skeleton, None, 0.0);
    assert_eq!(anim.sequence(), bow_idle, "standing: the bow's idle");
    let mut walking = AgentAnimator::new(0);
    walking.select(&unarmed, &skeleton, Some(WALK), 0.0);
    let walk = walking.sequence();
    walking.wield_changed();
    walking.select(&bow, &skeleton, Some(WALK), 0.0);
    assert_eq!(walking.sequence(), walk, "walking: kept");
}

/// **AN ATTACK WHOSE HIT IS LATER THAN ITS SEQUENCE'S PADS, THEN SWINGS**
/// (the attack warmup): a 2 s attack hits at 1 s; a
/// sequence without the hit trigger (0.001 s in) plays the pad (35) for
/// 0.999 s, then state 41 with its own sequence; a 0.05 s attack swings at
/// once; a fizzle returns a padded attack to idle and drops its pad end.
/// Fails on the attack installed at once over a long hit, the pad end never
/// firing, the fizzle leaving the pad.
#[test]
fn a_late_hit_pads_then_swings_and_a_fizzle_returns_to_idle() {
    use super::super::attack::{ATTACK_STATE, Attack, PAD_STATE};
    const ATTACK_HASH: u32 = 0x3123_4567;
    let tables = tables_with_states(&[(ATTACK_STATE, ATTACK_HASH, u32::MAX)], plain_words);
    let bytes = skeleton_of(&[
        (0, id(IDLE_HASH, U), 1000, 2000),
        (
            0,
            tables.sequence_id(ATTACK_HASH, U).expect("a slot"),
            3000,
            300_000,
        ),
    ]);
    let skeleton = Skeleton::parse(&bytes).expect("fixture parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables);
    let swing = set.run(ATTACK_STATE).map(|r| r.base);
    assert!(swing.is_some());
    let long = Attack {
        duration: 2.0,
        dual: false,
        skill: None,
    };
    let mut anim = AgentAnimator::new(0);
    anim.select(&set, &skeleton, None, 0.0);
    anim.attack_warmup(&set, &skeleton, &long);
    assert_eq!(anim.state(), Some(PAD_STATE));
    anim.select(&set, &skeleton, None, 0.9);
    assert_eq!(anim.state(), Some(PAD_STATE), "still padding");
    anim.select(&set, &skeleton, None, 0.2);
    assert_eq!((anim.state(), anim.sequence()), (Some(ATTACK_STATE), swing));
    let short = Attack {
        duration: 0.05,
        ..long
    };
    let mut quick = AgentAnimator::new(0);
    quick.select(&set, &skeleton, None, 0.0);
    quick.attack_warmup(&set, &skeleton, &short);
    assert_eq!(
        (quick.state(), quick.sequence()),
        (Some(ATTACK_STATE), swing)
    );
    let mut stopped = AgentAnimator::new(0);
    stopped.select(&set, &skeleton, None, 0.0);
    stopped.attack_warmup(&set, &skeleton, &long);
    stopped.attack_fizzle();
    stopped.select(&set, &skeleton, None, 2.0);
    assert_eq!(
        stopped.state(),
        Some(IDLE),
        "the fizzle's default, no swing"
    );
    let mut skill = AgentAnimator::new(0);
    skill.select(&set, &skeleton, None, 0.0);
    skill.attack_warmup(&set, &skeleton, &long);
    skill.fizzle(false);
    skill.select(&set, &skeleton, None, 2.0);
    skill.select(&set, &skeleton, None, 0.0);
    assert_ne!(
        skill.state(),
        Some(ATTACK_STATE),
        "a stopped attack skill does not swing later"
    );
}

/// **A DEATH FALLS, THE CORPSE HOLDS, A RESURRECTION GETS UP** (the
/// death status update / the action queue / end triggers 34 and 62): the fall
/// (62) installs at once and stays after its end; under the corpse flag a
/// default request answers 61 even moving; the get-up (34) returns to idle
/// at its end. Fails on the corpse back on idle after the fall, a walk request
/// obeyed, the get-up looping.
#[test]
fn a_death_falls_holds_and_a_resurrection_gets_up() {
    use super::super::death::{CORPSE_STATE, DEATH_STATE, RESURRECT_STATE};
    let bytes = fixture();
    let skeleton = Skeleton::parse(&bytes).expect("fixture parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables());
    let mut anim = AgentAnimator::new(0);
    anim.select(&set, &skeleton, None, 0.0);
    anim.death(&set, &skeleton);
    assert_eq!(anim.state(), Some(DEATH_STATE));
    anim.select(&set, &skeleton, None, 1.0);
    assert_eq!(
        anim.state(),
        Some(DEATH_STATE),
        "the fall's end installs nothing"
    );
    anim.select(&set, &skeleton, Some(WALK), 0.1);
    assert_eq!(anim.state(), Some(CORPSE_STATE), "a corpse never walks");
    anim.resurrect(&set, &skeleton);
    assert!(!anim.is_corpse());
    assert_eq!(anim.state(), Some(RESURRECT_STATE));
    anim.select(&set, &skeleton, None, 1.0);
    anim.select(&set, &skeleton, None, 0.0);
    assert_eq!(anim.state(), Some(IDLE), "the get-up ends in the default");
}

/// **THE PICK-UP ACTION'S GATE**: from idle the
/// pick-up state `0x21` installs with its sequence; from a state of higher
/// priority (the attack-like 1280) nothing changes. Fails on the pick-up never
/// played, or cutting an attack.
#[test]
fn the_pickup_plays_below_its_priority_only() {
    use super::PICKUP_STATE;
    const PICKUP_HASH: u32 = 0x2123_4567;
    const PICKUP_PRIO: u32 = 100;
    let words = |state: u8| {
        if state == PICKUP_STATE {
            (
                PICKUP_PRIO,
                0,
                0,
                0,
                eden_assets::model::SEQUENCE_FLAG_ONE_SHOT,
            )
        } else {
            plain_words(state)
        }
    };
    let tables = tables_with_states(&[(PICKUP_STATE, PICKUP_HASH, u32::MAX)], words);
    let bytes = skeleton_of(&[
        (0, id(IDLE_HASH, U), 1000, 2000),
        (
            0,
            tables.sequence_id(PICKUP_HASH, U).expect("a slot"),
            3000,
            60_000,
        ),
    ]);
    let skeleton = Skeleton::parse(&bytes).expect("fixture parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables);
    let bend = set.run(PICKUP_STATE).map(|r| r.base);
    assert!(bend.is_some());
    let mut anim = AgentAnimator::new(0);
    anim.select(&set, &skeleton, None, 0.0);
    anim.pickup(&set, &skeleton);
    assert_eq!((anim.state(), anim.sequence()), (Some(PICKUP_STATE), bend));
    let mut busy = AgentAnimator::new(0);
    busy.update(&set, &skeleton, STATE_61, 0.0);
    busy.pickup(&set, &skeleton);
    assert_eq!(busy.state(), Some(STATE_61), "a higher priority stays");
}

/// **THE PICK-UP ENDS IN THE DEFAULT ANIMATION** (end
/// trigger 33 → the default animation): the pick-up, entered from a run, holds
/// over the run (its priority 80 above the movement states' 64) while it plays,
/// then the run comes back moving and idle standing. Fails on the state stuck
/// at 33 — the run refused by the gate, the stationary arm off since the run's
/// flag 8 left with it — until an attack (`ATTACK_PRIO`) replaced it.
#[test]
fn the_pickup_ends_in_the_default_animation() {
    use super::PICKUP_STATE;
    const PICKUP_HASH: u32 = 0x2123_4567;
    // The client's descriptor for 33: priority 0x50,
    // nothing held, one-shot.
    const PICKUP_PRIO: u32 = 0x50;
    let words = |state: u8| {
        if state == PICKUP_STATE {
            (
                PICKUP_PRIO,
                0,
                0,
                0,
                eden_assets::model::SEQUENCE_FLAG_ONE_SHOT,
            )
        } else {
            plain_words(state)
        }
    };
    let tables = tables_with_states(&[(PICKUP_STATE, PICKUP_HASH, u32::MAX)], words);
    let bytes = skeleton_of(&[
        (0, id(IDLE_HASH, U), 1000, 2000),
        (0, id(RUN_HASH, U), 5000, 6000),
        (
            0,
            tables.sequence_id(PICKUP_HASH, U).expect("a slot"),
            10_000,
            60_000,
        ),
    ]);
    let skeleton = Skeleton::parse(&bytes).expect("fixture parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables);
    for (after, expected) in [(Some(RUN), RUN), (None, IDLE)] {
        let mut anim = AgentAnimator::new(0);
        anim.select(&set, &skeleton, Some(RUN), 0.0);
        anim.pickup(&set, &skeleton);
        assert_eq!(anim.state(), Some(PICKUP_STATE));
        anim.select(&set, &skeleton, Some(RUN), 0.1);
        assert_eq!(anim.state(), Some(PICKUP_STATE), "the run waits");
        // Past the 0.5 s pick-up: its end, then the default.
        anim.select(&set, &skeleton, after, 1.0);
        anim.select(&set, &skeleton, after, 0.0);
        assert_eq!(anim.state(), Some(expected), "{after:?}");
    }
}

/// **A HIT'S FLINCH BLENDS OVER THE STATE, IT DOES NOT REPLACE IT** (the
/// contact hit: the sequence of `(wield, 0x35)` then
/// the sequence blend `(…, 0.25, 0.05, 0.2, 0.5)`; critical `0.4, 0.1,
/// 0.3, 0.8`): the run stays the state and its clip, the flinch is drawn
/// over it at the ratio's ramp; a second hit during it adds nothing; a
/// corpse does not flinch. Fails on the flinch installed as a state (the run
/// stopped), stacked, or a corpse twitching.
#[test]
fn a_flinch_blends_over_the_state_without_replacing_it() {
    use super::FLINCH_STATE;
    const FLINCH_HASH: u32 = 0x3523_4567;
    let tables = tables_with_states(&[(FLINCH_STATE, FLINCH_HASH, u32::MAX)], plain_words);
    let bytes = skeleton_of(&[
        (0, id(IDLE_HASH, U), 1000, 2000),
        (0, id(RUN_HASH, U), 5000, 60_000),
        (
            0,
            tables.sequence_id(FLINCH_HASH, U).expect("a slot"),
            100_000,
            160_000,
        ),
    ]);
    let skeleton = Skeleton::parse(&bytes).expect("fixture parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables);
    let flinch = set.run(FLINCH_STATE).map(|r| r.base);
    let mut anim = AgentAnimator::new(0);
    anim.select(&set, &skeleton, Some(RUN), 0.0);
    let run = anim.sequence();
    assert_eq!(anim.flinch(&set, &skeleton, false, 0), flinch);
    assert!(anim.is_blending());
    assert_eq!(anim.flinch(&set, &skeleton, true, 0), None, "one at a time");
    // 0.025 s in: half-way up the 0.05 s rise, at ratio 0.5.
    anim.select(&set, &skeleton, Some(RUN), 0.025);
    assert_eq!((anim.state(), anim.sequence()), (Some(RUN), run));
    assert_eq!(anim.outgoing_sequence(), flinch);
    let (_, weight) = anim.blend().expect("drawn over the run");
    assert!((weight - 0.25).abs() < 1e-3, "{weight}");
    anim.select(&set, &skeleton, Some(RUN), 0.3);
    assert!(!anim.is_blending(), "0.25 s: over");
    anim.death(&set, &skeleton);
    assert_eq!(anim.flinch(&set, &skeleton, false, 0), None, "a corpse");
}

/// **A RELEASE OR SWING THE TRIGGER QUEUE INSTALLS IS DRAWN FADING IN THE
/// FRAME IT FIRES** (the frame advance runs the trigger queue
/// before the agents' render and its time advance): a padded attack's swing
/// installs with the pad blended out at `1 − dt / 0.2`, not the swing alone
/// for one frame. Fails on the trigger fired after the frame's time advance,
/// its weight the frame before's (`0`): the new clip alone, then the fade from
/// `≈1`.
#[test]
fn a_swing_the_pad_end_installs_fades_in_the_same_frame() {
    use super::super::attack::{ATTACK_STATE, Attack, PAD_STATE};
    const ATTACK_HASH: u32 = 0x3123_4567;
    // The pad's own clip: without one the pad plays the sequence lookup's failure
    // answer, sequence 0, which is the swing's here, and a same-clip
    // install of a looping state is skipped (no fade, in the client too).
    const PAD_HASH: u32 = 0x3123_4568;
    let tables = tables_with_states(
        &[
            (ATTACK_STATE, ATTACK_HASH, u32::MAX),
            (PAD_STATE, PAD_HASH, u32::MAX),
        ],
        plain_words,
    );
    let bytes = skeleton_of(&[
        (0, id(IDLE_HASH, U), 1000, 2000),
        (
            0,
            tables.sequence_id(ATTACK_HASH, U).expect("a slot"),
            3000,
            300_000,
        ),
        (
            0,
            tables.sequence_id(PAD_HASH, U).expect("a slot"),
            400_000,
            500_000,
        ),
    ]);
    let skeleton = Skeleton::parse(&bytes).expect("fixture parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables);
    let mut anim = AgentAnimator::new(0);
    anim.select(&set, &skeleton, None, 0.0);
    anim.attack_warmup(
        &set,
        &skeleton,
        &Attack {
            duration: 2.0,
            dual: false,
            skill: None,
        },
    );
    assert_eq!(anim.state(), Some(PAD_STATE));
    let pad = anim.sequence();
    anim.select(&set, &skeleton, None, 0.9);
    assert_eq!(anim.state(), Some(PAD_STATE), "still padding");
    // The pad ends 0.999 s in: this 0.1 s frame fires the swing.
    anim.select(&set, &skeleton, None, 0.1);
    assert_eq!(anim.state(), Some(ATTACK_STATE), "swung");
    let (_, w) = anim.blend().expect("the pad is drawn fading out now");
    assert!((w - 0.5).abs() < 0.01, "1 - 0.1 / 0.2: {w}");
    assert_eq!(anim.outgoing_sequence(), pad);
}

/// **THE CLASS OVERRIDE PLAYS STATE 15 ON THE NEW MODEL, THEN THE
/// DEFAULT** (the sequence of
/// `(wield, 0xf)` → the animation set `(0xf, …)`; end trigger 15 →
/// the default animation). A model without the state is left to the default
/// animation. Fails when state 15 is not installed, or the agent stays in it
/// past its end.
#[test]
fn a_class_override_plays_its_state_then_the_default() {
    use crate::agent_model::class_override::OVERRIDE_STATE;
    const OVERRIDE_HASH: u32 = 0x2133_0f0f;
    let words = |state: u8| {
        if state == OVERRIDE_STATE {
            (0, 0, 0, 0, eden_assets::model::SEQUENCE_FLAG_ONE_SHOT)
        } else {
            plain_words(state)
        }
    };
    let tables = tables_with_states(&[(OVERRIDE_STATE, OVERRIDE_HASH, u32::MAX)], words);
    let bytes = skeleton_of(&[
        (0, id(IDLE_HASH, U), 1000, 2000),
        (
            0,
            tables.sequence_id(OVERRIDE_HASH, U).expect("a slot"),
            3000,
            60_000,
        ),
    ]);
    let skeleton = Skeleton::parse(&bytes).expect("fixture parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables);
    let mut anim = AgentAnimator::new(0);
    assert!(anim.class_override(&set, &skeleton));
    assert_eq!(anim.state(), Some(OVERRIDE_STATE));
    anim.select(&set, &skeleton, None, 0.1);
    assert_eq!(anim.state(), Some(OVERRIDE_STATE), "still playing");
    // Past the 0.57 s sequence: its end, then the default.
    anim.select(&set, &skeleton, None, 1.0);
    anim.select(&set, &skeleton, None, 0.0);
    assert_eq!(anim.state(), Some(IDLE));
    // A model without state 15: nothing installed.
    let plain = skeleton_of(&[(0, id(IDLE_HASH, U), 1000, 2000)]);
    let plain = Skeleton::parse(&plain).expect("fixture parses");
    let plain_set = AnimationSet::resolve(&plain, DEFAULT_WIELD, &tables);
    let mut anim = AgentAnimator::new(0);
    assert!(!anim.class_override(&plain_set, &plain));
    assert_eq!(anim.state(), None);
}

/// **A KNOCKDOWN FALLS, LIES AND GETS UP IN TIME** (the stun effect, end
/// trigger 0x38, trigger 0x13, end trigger 0x3a): a 3 s stun plays the
/// fall (0x38), then lies (0x39), then the get-up (0x3a) starts 1 s before
/// the stun ends and returns to idle at its end; flinches are off while
/// down; an attack-priority state is not cut. A 1 s stun shortens the fall
/// and the get-up to half each. Fails when the agent stays standing.
#[test]
fn a_knockdown_falls_lies_and_gets_up() {
    use super::super::stun::{DOWN_STATE, FALL_STATE, RECOVERY_STATE};
    const FALL_HASH: u32 = 0x3811_1111;
    const DOWN_HASH: u32 = 0x3922_2222;
    const RECOVERY_HASH: u32 = 0x3A33_3333;
    const DOWN_PRIO: u32 = 0x200;
    let words = |state: u8| match state {
        FALL_STATE | RECOVERY_STATE => (
            DOWN_PRIO,
            super::AGENT_FLAG_NO_FLINCH,
            0,
            0,
            eden_assets::model::SEQUENCE_FLAG_ONE_SHOT,
        ),
        DOWN_STATE => (DOWN_PRIO, super::AGENT_FLAG_NO_FLINCH, 0, 0, 0),
        _ => plain_words(state),
    };
    let tables = tables_with_states(
        &[
            (FALL_STATE, FALL_HASH, u32::MAX),
            (DOWN_STATE, DOWN_HASH, u32::MAX),
            (RECOVERY_STATE, RECOVERY_HASH, u32::MAX),
        ],
        words,
    );
    let slot = |hash: u32| tables.sequence_id(hash, U).expect("a slot");
    // Fall and get-up 1 s each (100 000 ticks), lying 0.5 s.
    let bytes = skeleton_of(&[
        (0, id(IDLE_HASH, U), 1000, 2000),
        (0, slot(FALL_HASH), 10_000, 110_000),
        (0, slot(DOWN_HASH), 200_000, 250_000),
        (0, slot(RECOVERY_HASH), 300_000, 400_000),
    ]);
    let skeleton = Skeleton::parse(&bytes).expect("fixture parses");
    let set = AnimationSet::resolve(&skeleton, DEFAULT_WIELD, &tables);
    let mut anim = AgentAnimator::new(0);
    anim.select(&set, &skeleton, None, 0.0);
    anim.stun(&set, &skeleton, 3.0);
    assert_eq!(anim.state(), Some(FALL_STATE), "the fall at once");
    anim.select(&set, &skeleton, Some(WALK), 0.5);
    assert_eq!(anim.state(), Some(FALL_STATE), "no walk while falling");
    anim.select(&set, &skeleton, None, 0.6);
    assert_eq!(anim.state(), Some(DOWN_STATE), "lying after the fall");
    anim.select(&set, &skeleton, None, 0.8);
    assert_eq!(anim.state(), Some(DOWN_STATE), "still down at 1.9 s");
    anim.select(&set, &skeleton, None, 0.2);
    assert_eq!(anim.state(), Some(RECOVERY_STATE), "the get-up from 2 s");
    anim.select(&set, &skeleton, None, 1.05);
    anim.select(&set, &skeleton, None, 0.0);
    assert_eq!(anim.state(), Some(IDLE), "standing when the stun ends");

    let mut short = AgentAnimator::new(0);
    short.select(&set, &skeleton, None, 0.0);
    short.stun(&set, &skeleton, 1.0);
    short.select(&set, &skeleton, None, 0.45);
    assert_eq!(short.state(), Some(FALL_STATE));
    short.select(&set, &skeleton, None, 0.1);
    assert_eq!(
        short.state(),
        Some(RECOVERY_STATE),
        "half-length get-up at 0.5 s"
    );

    let mut busy = AgentAnimator::new(0);
    busy.update(&set, &skeleton, STATE_61, 0.0);
    busy.stun(&set, &skeleton, 3.0);
    assert_eq!(busy.state(), Some(STATE_61), "a higher priority stays");
}

/// The stun timing: lengths kept when the stun is long enough, both
/// scaled to fit a shorter one.
#[test]
fn the_stun_timing_scales_to_a_short_stun() {
    use super::super::stun::timing;
    assert_eq!(timing(3.0, 1.0, 0.5), (1.0, 0.5));
    assert_eq!(timing(0.75, 1.0, 0.5), (0.5, 0.25));
}
