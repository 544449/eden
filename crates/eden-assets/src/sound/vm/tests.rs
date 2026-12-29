use super::*;
use crate::sound::script::SoundScript;

/// Builds a script from raw byte-code and a list of constant-pool entries.
fn script(strings: &[&str], code: &[u8]) -> SoundScript {
    let mut pool = Vec::new();
    for s in strings {
        for unit in s.encode_utf16() {
            pool.extend_from_slice(&unit.to_le_bytes());
        }
        pool.extend_from_slice(&0u16.to_le_bytes());
    }
    SoundScript::from_chunks(&pool, code)
}

fn push_imm(value: i32) -> [u8; 5] {
    let b = value.cast_unsigned().to_le_bytes();
    [Opcode::PushImm.to_byte(), b[0], b[1], b[2], b[3]]
}

fn run(script: &SoundScript) -> (Context, RunOutcome) {
    let mut ctx = Context::new();
    let mut env = ScriptEnv::default();
    let outcome = ctx.run(script, &mut env);
    (ctx, outcome)
}

#[test]
fn arithmetic_and_comparison_run_on_the_operand_stack() {
    let mut code = Vec::new();
    code.extend_from_slice(&push_imm(7));
    code.extend_from_slice(&push_imm(5));
    code.push(Opcode::Sub.to_byte()); // 7 - 5
    code.extend_from_slice(&push_imm(2));
    code.push(Opcode::Eq.to_byte()); // == 2
    let s = script(&[], &code);
    let (ctx, outcome) = run(&s);
    assert_eq!(ctx.stack(), [1]);
    assert_eq!(outcome.stop, StopReason::Halted);
    assert_eq!(outcome.soft_faults, 0);
    assert_eq!(outcome.delay_ms, DELAY_FINISHED_MS);
}

#[test]
fn store_var_peeks_and_does_not_pop() {
    let mut code = push_imm(42).to_vec();
    code.extend_from_slice(&[Opcode::StoreVar.to_byte(), 3]);
    let s = script(&[], &code);
    let (ctx, _) = run(&s);
    assert_eq!(ctx.stack(), [42], "STORE_VAR must not consume the value");
    assert_eq!(ctx.registers()[3], 42);
}

#[test]
fn a_register_index_past_the_file_is_replaced_with_zero_and_counted() {
    // STORE_VAR 200 writes V[0] and does not fault; PUSH_VAR 200 faults
    // and reads V[0]. The value is non-zero so that a STORE_VAR which
    // dropped the write instead of redirecting it leaves V[0] == 0.
    let mut code = push_imm(99).to_vec();
    code.extend_from_slice(&[
        Opcode::StoreVar.to_byte(),
        200,
        Opcode::PushVar.to_byte(),
        200,
    ]);
    let s = script(&[], &code);
    let (ctx, outcome) = run(&s);
    assert_eq!(ctx.registers()[0], 99, "STORE_VAR 200 lands in V[0]");
    assert_eq!(ctx.stack(), [99, 99], "PUSH_VAR 200 reads V[0]");
    assert_eq!(outcome.soft_faults, 1, "only PUSH_VAR faults");
    // The fault did not halt: the appended END is the fourth instruction.
    assert_eq!(outcome.executed, 4);
    assert_eq!(outcome.stop, StopReason::Halted);
}

#[test]
fn stack_underflow_is_counted_and_does_not_halt() {
    // ADD on an empty stack: two soft faults, and execution continues to
    // the appended END.
    let code = [Opcode::Add.to_byte()];
    let s = script(&[], &code);
    let (_, outcome) = run(&s);
    assert_eq!(outcome.soft_faults, 2);
    assert_eq!(outcome.stop, StopReason::Halted);
    assert_eq!(outcome.executed, 2, "ADD then the appended END");
}

#[test]
fn a_push_beyond_the_stack_is_dropped_rather_than_growing_it() {
    let mut code = Vec::new();
    for i in 0..40 {
        code.extend_from_slice(&push_imm(i));
    }
    let s = script(&[], &code);
    let (ctx, outcome) = run(&s);
    assert_eq!(ctx.stack().len(), STACK_CAPACITY);
    assert_eq!(ctx.stack()[STACK_CAPACITY - 1], 31, "later pushes are lost");
    assert_eq!(outcome.soft_faults, 0);
}

#[test]
fn a_backward_jump_is_stopped_by_the_instruction_budget() {
    // JMP 0 -- an unconditional infinite loop.
    let code = [Opcode::Jmp.to_byte(), 0, 0];
    let s = script(&[], &code);
    let (ctx, outcome) = run(&s);
    assert_eq!(outcome.stop, StopReason::BudgetExhausted);
    assert_eq!(outcome.executed, INSTRUCTION_BUDGET);
    assert!(ctx.is_halted());
    // And re-running a halted context does nothing at all.
    let mut ctx = ctx;
    let again = ctx.run(&s, &mut ScriptEnv::default());
    assert_eq!(again.executed, 0);
    assert_eq!(again.stop, StopReason::Halted);
}

#[test]
fn a_jump_past_the_end_ends_the_run_without_halting() {
    let code = [Opcode::Jmp.to_byte(), 0xF0, 0x00];
    let s = script(&[], &code);
    let (ctx, outcome) = run(&s);
    assert_eq!(outcome.stop, StopReason::Ended);
    assert_eq!(ctx.pc(), Pc::At(0x00F0));
}

#[test]
fn an_unknown_opcode_faults_and_halts() {
    let s = script(&[], &[0x30]);
    let (ctx, outcome) = run(&s);
    assert!(matches!(
        outcome.stop,
        StopReason::Fault(ScriptDecodeError::UnknownOpcode { offset: 0, .. })
    ));
    assert!(ctx.is_halted());
    assert_eq!(outcome.effects, []);
}

#[test]
fn a_truncated_trailing_instruction_faults() {
    // JMP needs three bytes; with the loader's appended END there are two.
    let s = script(&[], &[Opcode::Jmp.to_byte()]);
    let (_, outcome) = run(&s);
    assert!(matches!(
        outcome.stop,
        StopReason::Fault(ScriptDecodeError::TruncatedOperand { .. })
    ));
}

#[test]
fn wait_clamps_its_delay_and_yields() {
    let mut code = push_imm(1_500).to_vec();
    code.push(Opcode::Wait.to_byte());
    let s = script(&[], &code);
    let (ctx, outcome) = run(&s);
    assert_eq!(outcome.stop, StopReason::Wait);
    assert_eq!(outcome.delay_ms, 1_500);
    assert!(!ctx.is_halted(), "a well-formed WAIT resumes");
    assert_eq!(ctx.pc(), Pc::At(6));
}

#[test]
fn an_out_of_range_wait_is_the_one_fault_that_actually_halts() {
    let mut code = push_imm(WAIT_MAX_MS + 1).to_vec();
    code.push(Opcode::Wait.to_byte());
    let s = script(&[], &code);
    let (ctx, outcome) = run(&s);
    assert_eq!(outcome.stop, StopReason::Wait);
    assert_eq!(outcome.delay_ms, WAIT_MIN_MS.cast_unsigned());
    assert_eq!(outcome.soft_faults, 1);
    assert!(
        ctx.is_halted(),
        "WAIT assigns pc before the clamp, so its fault marker survives"
    );
}

#[test]
fn play_music_yields_a_request_and_plays_nothing() {
    // Stack, deepest first: a, b, c, nameIndex.
    let mut code = Vec::new();
    for v in [11, 22, 33, 0] {
        code.extend_from_slice(&push_imm(v));
    }
    code.push(Opcode::PlayMusic.to_byte());
    let s = script(&["Music\\Prophecies\\track.mp3"], &code);
    let (ctx, outcome) = run(&s);
    assert_eq!(outcome.effects.len(), 1);
    let Effect::PlayMusic(request) = &outcome.effects[0] else {
        panic!("expected PlayMusic, got {:?}", outcome.effects[0]);
    };
    assert_eq!(
        request.name.as_deref(),
        Some("Music\\Prophecies\\track.mp3")
    );
    assert_eq!(request.artistry_tokens, [11, 22, 33]);
    assert_eq!(request.flags & 0xF, 3, "PlayMusic forces the type field");
    assert!(ctx.music_playing());
    // Music still live: the run reports the 100 ms re-entry.
    assert_eq!(outcome.delay_ms, DELAY_STILL_PLAYING_MS);
}

#[test]
fn play_music_with_an_unresolvable_index_starts_nothing() {
    let mut code = Vec::new();
    for v in [0, 0, 0, 9] {
        code.extend_from_slice(&push_imm(v));
    }
    code.push(Opcode::PlayMusic.to_byte());
    let s = script(&["only-one"], &code);
    let (ctx, outcome) = run(&s);
    assert_eq!(outcome.effects, []);
    assert!(!ctx.music_playing());
}

#[test]
fn play_snapshots_the_voice_parameters_then_restores_the_flags() {
    let mut code = Vec::new();
    code.extend_from_slice(&push_imm(-2_500));
    code.push(Opcode::SetVolume.to_byte());
    code.extend_from_slice(&push_imm(1)); // envelope time
    code.extend_from_slice(&push_imm(-1_000)); // envelope millibels
    code.push(Opcode::EnvVolume.to_byte());
    code.extend_from_slice(&push_imm(0));
    code.push(Opcode::Play.to_byte());
    let s = script(&["Sound\\step.mp3"], &code);
    let (ctx, outcome) = run(&s);

    let Some(Effect::PlaySound(voice)) = outcome.effects.first() else {
        panic!("expected PlaySound, got {:?}", outcome.effects);
    };
    assert_eq!(voice.name.as_deref(), Some("Sound\\step.mp3"));
    assert_eq!(voice.volume_millibels, -2_500);
    assert_eq!(voice.flags & 0x80, 0x80, "SET_VOLUME sets its flag");
    // The first key is at a non-zero time, so an implicit key at time 0 is
    // put in front of it.
    assert_eq!(
        voice.volume_envelope,
        [
            EnvelopeKey {
                time: 0,
                value: -1_000.0
            },
            EnvelopeKey {
                time: 1,
                value: -1_000.0
            }
        ]
    );
    // PLAY restores the saved flag word -- `0 | 1` for `Context::new()`
    // -- and clears the envelopes.
    assert_eq!(ctx.flags(), 1);
    assert_eq!(ctx.live_voices(), 1);
}

#[test]
fn a_music_typed_context_plays_music_from_a_plain_play() {
    // SET_CATEGORY leaves `flags & 0xf == 0`; force the music type by
    // running PLAY_MUSIC first, which sets it, then PLAY.
    let mut code = Vec::new();
    for v in [0, 0, 0, 0] {
        code.extend_from_slice(&push_imm(v));
    }
    code.push(Opcode::PlayMusic.to_byte());
    code.extend_from_slice(&push_imm(1));
    code.push(Opcode::Play.to_byte());
    let s = script(&["first.mp3", "second.mp3"], &code);
    let (_, outcome) = run(&s);
    assert_eq!(outcome.effects.len(), 2);
    let Effect::PlayMusic(second) = &outcome.effects[1] else {
        panic!("PLAY on a music-typed context must play music");
    };
    assert_eq!(second.name.as_deref(), Some("second.mp3"));
    assert_eq!(second.artistry_tokens, [0, 0, 0]);
}

#[test]
fn wait_playback_blocks_while_a_voice_is_live_and_passes_once_it_is_not() {
    let s = script(&[], &[Opcode::WaitPlayback.to_byte()]);
    let mut ctx = Context::new();
    let mut env = ScriptEnv::default();
    ctx.set_live_voices(1);
    let blocked = ctx.run(&s, &mut env);
    assert_eq!(blocked.stop, StopReason::BlockedOnPlayback);
    assert_eq!(blocked.delay_ms, DELAY_BLOCKED_MS);
    assert_eq!(ctx.pc(), Pc::At(0), "pc stays on the blocking instruction");

    ctx.set_live_voices(0);
    let resumed = ctx.run(&s, &mut env);
    assert_eq!(resumed.stop, StopReason::Halted);
    assert_eq!(resumed.delay_ms, DELAY_FINISHED_MS);
}

/// `PUSH value; PUSH key; <set>` — the two-operand store both scopes use.
fn store(value: i32, key: i32, opcode: Opcode) -> Vec<u8> {
    let mut code = push_imm(value).to_vec();
    code.extend_from_slice(&push_imm(key));
    code.push(opcode.to_byte());
    code
}

/// `PUSH key; <get>`.
fn load(key: i32, opcode: Opcode) -> Vec<u8> {
    let mut code = push_imm(key).to_vec();
    code.push(opcode.to_byte());
    code
}

/// Runs `code` on `ctx` from offset 0 with an empty stack, keeping
/// everything else the context holds, and returns the stack the run
/// leaves.
fn run_on(ctx: &mut Context, env: &mut ScriptEnv, code: &[u8]) -> Vec<i32> {
    ctx.pc = Pc::At(0);
    ctx.sp = 0;
    ctx.run(&script(&[], code), env);
    ctx.stack().to_vec()
}

#[test]
fn key_values_are_per_context_and_global_vars_are_shared() {
    // The same key in both scopes and both contexts, with non-zero
    // values, because a missing key reads 0.
    let mut env = ScriptEnv::default();
    let mut ctx_a = Context::new();
    let mut ctx_b = Context::new();

    // 1. Isolation between contexts.
    let mut code = store(1234, 77, Opcode::SetKeyVal);
    code.extend_from_slice(&load(77, Opcode::GetKeyVal));
    assert_eq!(run_on(&mut ctx_a, &mut env, &code), [1234], "own write");
    let mut code = store(5678, 77, Opcode::SetKeyVal);
    code.extend_from_slice(&load(77, Opcode::GetKeyVal));
    assert_eq!(run_on(&mut ctx_b, &mut env, &code), [5678], "own write");
    assert_eq!(
        run_on(&mut ctx_a, &mut env, &load(77, Opcode::GetKeyVal)),
        [1234],
        "B's SET_KEYVAL must not reach A"
    );

    // 2. Isolation from the global scope, in both directions.
    assert_eq!(
        run_on(&mut ctx_a, &mut env, &load(77, Opcode::GetGlobalVar)),
        [0],
        "a per-context key is not a global"
    );
    run_on(&mut ctx_a, &mut env, &store(9, 77, Opcode::SetGlobalVar));
    assert_eq!(
        run_on(&mut ctx_a, &mut env, &load(77, Opcode::GetKeyVal)),
        [1234],
        "a global write does not overwrite the per-context key"
    );

    // 3. Positive control: the global table IS shared, so a VM that
    // drops writes cannot pass steps 1 and 2.
    assert_eq!(
        run_on(&mut ctx_b, &mut env, &load(77, Opcode::GetGlobalVar)),
        [9],
        "B sees A's SET_GLOBAL_VAR"
    );
}

#[test]
fn an_artistry_key_is_reported_as_its_own_effect() {
    // The literal, not `ARTISTRY_KEYS[1]`: the constant is what is under
    // test.
    let s = script(
        &[],
        &store(5, 0x9735_747C_u32.cast_signed(), Opcode::SetGlobalVar),
    );
    let (_, outcome) = run(&s);
    assert_eq!(
        outcome.effects,
        [Effect::SetArtistryData { slot: 1, value: 5 }]
    );

    // The transposed-nibble value is an ordinary global, not slot 1.
    let s = script(
        &[],
        &store(5, 0x9735_7C7C_u32.cast_signed(), Opcode::SetGlobalVar),
    );
    let (_, outcome) = run(&s);
    assert!(
        outcome.effects.is_empty(),
        "0x97357c7c is not an Artistry key: {:?}",
        outcome.effects
    );
}

#[test]
fn set_mode_is_ignored_once_pan_has_been_set() {
    // 0x0e sets pan from a popped percentage.
    let mut code = push_imm(50).to_vec();
    code.push(Opcode::SetPanPct.to_byte());
    code.extend_from_slice(&push_imm(2));
    code.push(Opcode::SetMode.to_byte());
    let s = script(&[], &code);
    let (ctx, _) = run(&s);
    assert_eq!(ctx.flags() & MODE_FLAGS[2], 0, "the flags & 0x100 guard");

    // Without SET_PAN_PCT the same mode applies.
    let mut code = push_imm(2).to_vec();
    code.push(Opcode::SetMode.to_byte());
    let s = script(&[], &code);
    let (ctx, _) = run(&s);
    assert_eq!(ctx.flags() & MODE_FLAGS[2], MODE_FLAGS[2]);
}

#[test]
fn envelope_keys_are_capped_and_the_drops_are_counted() {
    // A script that appends one pan-envelope key, waits, and loops. The array
    // would grow without limit across these runs; Eden's cap is what stops it,
    // and nothing else does -- the instruction budget is per run, not per
    // context.
    let mut code = vec![Opcode::EnvPan.to_byte()];
    code.extend_from_slice(&push_imm(1));
    code.push(Opcode::Wait.to_byte());
    code.push(Opcode::Jmp.to_byte());
    code.extend_from_slice(&0u16.to_le_bytes());
    let s = script(&[], &code);
    let mut ctx = Context::new();
    let mut env = ScriptEnv::default();
    let mut dropped: u32 = 0;
    for _ in 0..MAX_ENVELOPE_KEYS + 8 {
        let outcome = ctx.run(&s, &mut env);
        assert_eq!(outcome.stop, StopReason::Wait);
        dropped = dropped.saturating_add(outcome.dropped_envelope_keys);
    }
    assert!(dropped > 0, "the cap must actually stop the growth");
    assert_eq!(ctx.pan_envelope.len(), MAX_ENVELOPE_KEYS);
}

#[test]
fn rand_no_repeat_never_returns_the_previous_value() {
    let mut rng = ClientRandom::new(7);
    for last in 0..8 {
        for _ in 0..64 {
            let v = rand_no_repeat(&mut rng, 0, 7, last);
            assert_ne!(v, last, "the whole point of 0x27");
            assert!((0..=7).contains(&v), "{v} left the range");
        }
    }
    // A range with one element cannot avoid it, and must still terminate:
    // the step is 1, 4 + 1 > hi, and the wrap takes it back to 4.
    let v = rand_no_repeat(&mut rng, 4, 4, 4);
    assert_eq!(v, 4, "single-element range wraps back to its only value");
}

#[test]
fn the_volume_curve_hits_its_two_anchors() {
    assert_eq!(volume_ratio_to_millibels(1.0), MAX_MILLIBELS);
    assert_eq!(volume_ratio_to_millibels(0.009), MIN_MILLIBELS);
    assert_eq!(volume_ratio_to_millibels(0.0), MIN_MILLIBELS);
    assert_eq!(volume_ratio_to_millibels(f32::NAN), MIN_MILLIBELS);
    // Monotone and inside the range everywhere else.
    let mut previous = MIN_MILLIBELS;
    for step in 1..=100 {
        let mb = volume_ratio_to_millibels(to_f32(step) / 100.0);
        assert!((MIN_MILLIBELS..=MAX_MILLIBELS).contains(&mb), "{mb}");
        assert!(mb >= previous, "not monotone at {step}");
        previous = mb;
    }
}

#[test]
fn the_volume_curve_is_2000_log10_truncated_and_jumps_at_one_percent() {
    // Only k == 2000 gives all three (times 2000.0, then truncated);
    // k == 5000 would give -1505 for 0.5.
    assert_eq!(volume_ratio_to_millibels(0.5), -602);
    assert_eq!(volume_ratio_to_millibels(0.08), -2193);
    assert_eq!(volume_ratio_to_millibels(0.07), -2309);
    // Discontinuous at the cut-off: -4000 at 0.01, the floor below it.
    assert_eq!(volume_ratio_to_millibels(0.01), -4000);
    assert_eq!(volume_ratio_to_millibels(0.0099), MIN_MILLIBELS);
}

/// `PUSH time; PUSH millibels; ENV_VOLUME`.
fn env_volume(time: i32, millibels: i32) -> Vec<u8> {
    let mut code = push_imm(time).to_vec();
    code.extend_from_slice(&push_imm(millibels));
    code.push(Opcode::EnvVolume.to_byte());
    code
}

const fn key(time: i32, value: f32) -> EnvelopeKey {
    EnvelopeKey { time, value }
}

#[test]
fn a_first_envelope_key_after_time_zero_gets_an_implicit_key_at_zero() {
    let s = script(&[], &env_volume(10, -1_000));
    let (ctx, outcome) = run(&s);
    assert_eq!(ctx.volume_envelope, [key(0, -1_000.0), key(10, -1_000.0)]);
    assert_eq!(outcome.soft_faults, 0);

    // A first key AT zero is not doubled.
    let s = script(&[], &env_volume(0, -500));
    let (ctx, _) = run(&s);
    assert_eq!(ctx.volume_envelope, [key(0, -500.0)]);
}

#[test]
fn an_envelope_key_earlier_than_the_last_is_rejected_comparing_unsigned() {
    let mut code = Vec::new();
    code.extend_from_slice(&env_volume(10, -1_000));
    code.extend_from_slice(&env_volume(10, -2_000)); // equal: accepted
    code.extend_from_slice(&env_volume(5, -3_000)); // earlier: rejected
    code.extend_from_slice(&env_volume(-1, -4_000)); // u32::MAX: accepted
    code.extend_from_slice(&env_volume(10, -5_000)); // below u32::MAX: rejected
    let s = script(&[], &code);
    let (ctx, outcome) = run(&s);
    assert_eq!(
        ctx.volume_envelope,
        [
            key(0, -1_000.0),
            key(10, -1_000.0),
            key(10, -2_000.0),
            key(-1, -4_000.0),
        ]
    );
    assert_eq!(outcome.soft_faults, 0, "a rejection is not a fault");
    assert_eq!(outcome.dropped_envelope_keys, 0, "nor is it the cap");
    assert_eq!(ctx.stack(), []);
}

#[test]
// Exact f32 compares on purpose: the values are the client's exact f32 results; a tolerance would accept a wrong one.
fn each_percent_opcode_divides_by_100_draws_nothing_and_sets_its_flag() {
    // 0x0e/0x0f/0x10. Values in range, and away from the defaults.
    let mut code = push_imm(-25).to_vec();
    code.push(Opcode::SetPanPct.to_byte());
    code.extend_from_slice(&push_imm(7));
    code.push(Opcode::SetVolumePct.to_byte());
    code.extend_from_slice(&push_imm(90));
    code.push(Opcode::SetPitchPct.to_byte());
    let s = script(&[], &code);
    let mut ctx = Context::new();
    let mut env = ScriptEnv::default();
    let outcome = ctx.run(&s, &mut env);
    assert!(ctx.stack().is_empty(), "each pops one: {:?}", ctx.stack());
    assert_eq!(ctx.pan, -0.25);
    assert_eq!(ctx.volume_millibels, -2_309, "trunc(2000 * log10(0.07))");
    assert_eq!(ctx.pitch, 0.9);
    assert_eq!(ctx.flags() & 0x380, 0x380);
    assert_eq!(outcome.soft_faults, 0);
    assert_eq!(env.rng, ClientRandom::default(), "no RNG draw");
}

#[test]
fn env_pan_and_env_pitch_pop_the_percentage_before_the_time() {
    // Stack, deepest first: time 10, value 50. Popping the time first would
    // give a key at t=50 with value 0.10.
    let mut code = push_imm(10).to_vec();
    code.extend_from_slice(&push_imm(50));
    code.push(Opcode::EnvPan.to_byte());
    code.extend_from_slice(&push_imm(0));
    code.push(Opcode::Play.to_byte());
    let s = script(&["a"], &code);
    let mut ctx = Context::new();
    let mut env = ScriptEnv::default();
    let outcome = ctx.run(&s, &mut env);
    let [Effect::PlaySound(voice)] = outcome.effects.as_slice() else {
        panic!("expected one PlaySound, got {:?}", outcome.effects);
    };
    assert_eq!(voice.pan_envelope, [key(0, 0.5), key(10, 0.5)]);
    assert_eq!(voice.flags & 0x0020_0100, 0x0020_0100);
    assert!(ctx.stack().is_empty(), "PLAY took the 0; nothing is left");
    assert_eq!(outcome.soft_faults, 0);
    assert_eq!(env.rng, ClientRandom::default(), "no RNG draw");

    // The same for pitch, 0x16. Swapped pops would read 0.10, which is
    // below the pitch floor, and a time of 150.
    let mut code = push_imm(10).to_vec();
    code.extend_from_slice(&push_imm(150));
    code.push(Opcode::EnvPitch.to_byte());
    let s = script(&[], &code);
    let (ctx, outcome) = run(&s);
    assert_eq!(ctx.pitch_envelope, [key(0, 1.5), key(10, 1.5)]);
    assert_eq!(ctx.flags() & 0x0010_0200, 0x0010_0200);
    assert_eq!(ctx.stack(), []);
    assert_eq!(outcome.soft_faults, 0);
}

#[test]
// Exact f32 compares on purpose: the values are the client's exact f32 results; a tolerance would accept a wrong one.
fn an_out_of_range_percentage_faults_substitutes_lo_and_does_not_halt() {
    // 150% is above pan's hi; the result is lo (-1.0), not a clamp to hi.
    let mut code = push_imm(150).to_vec();
    code.push(Opcode::SetPanPct.to_byte());
    code.extend_from_slice(&push_imm(5));
    code.push(Opcode::Wait.to_byte());
    let s = script(&[], &code);
    let (ctx, outcome) = run(&s);
    // The literal, not `PAN_RANGE.0`: the constant is what is under test.
    assert_eq!(ctx.pan, -1.0);
    assert_eq!(outcome.soft_faults, 1);
    assert_eq!(outcome.stop, StopReason::Wait);
    assert_eq!(outcome.delay_ms, 5, "execution reached the WAIT");
    assert!(!ctx.is_halted(), "pc = -1 is overwritten by pc = next");
    assert_eq!(ctx.stack(), []);

    // Above hi and below lo, for volume and pitch: both give lo.
    let mut code = push_imm(101).to_vec();
    code.push(Opcode::SetVolumePct.to_byte());
    code.extend_from_slice(&push_imm(10));
    code.push(Opcode::SetPitchPct.to_byte());
    let s = script(&[], &code);
    let (ctx, outcome) = run(&s);
    assert_eq!(ctx.volume_millibels, MIN_MILLIBELS, "lo = 0.0, not hi");
    assert_eq!(ctx.pitch, 0.2);
    assert_eq!(outcome.soft_faults, 2);
    assert_eq!(ctx.stack(), []);

    // An empty stack underflows onto slot 0, which still holds the 50
    // the first 0x0e popped. A helper that returned 0 instead of reading
    // the stale slot would give pan 0.0.
    let mut code = push_imm(50).to_vec();
    code.extend_from_slice(&[Opcode::SetPanPct.to_byte(), Opcode::SetPanPct.to_byte()]);
    let s = script(&[], &code);
    let (ctx, outcome) = run(&s);
    assert_eq!(ctx.pan, 0.5);
    assert_eq!(outcome.soft_faults, 1, "only the second 0x0e underflows");
}

#[test]
// Exact f32 compares on purpose: the values are the client's exact f32 results; a tolerance would accept a wrong one.
fn a_new_context_starts_from_the_client_creation_state() {
    // `Context::new()` is creation with flags 0: the live flags and the
    // restore copy are both `0 | 1`, and pitch starts at zero, not 1.0.
    let mut code = push_imm(0).to_vec();
    code.push(Opcode::Play.to_byte());
    let s = script(&["a"], &code);
    let (ctx, outcome) = run(&s);
    let [Effect::PlaySound(voice)] = outcome.effects.as_slice() else {
        panic!("expected one PlaySound, got {:?}", outcome.effects);
    };
    assert_eq!(voice.flags, 1);
    assert_eq!(voice.pitch, 0.0);
    assert_eq!(ctx.flags(), 1, "PLAY restores from the restore copy");
    assert_eq!(Context::new(), Context::create([0.0; 3], 0.0, 0));
}

#[test]
// Exact f32 compares on purpose: the values are the client's exact f32 results; a tolerance would accept a wrong one.
fn create_masks_the_flags_into_both_words_and_keeps_the_callers_float_and_position() {
    // All 32 bits set, so a missing mask, a missing `| 1` and a missing
    // write to the restore copy each give a different word.
    let mut ctx = Context::create([1.0, 2.0, 3.0], 2.5, 0xFFFF_FFFF);
    assert_eq!(ctx.flags(), 0x8001_A001, "(flags & 0x8001a000) | 1");
    assert_eq!(ctx.state, 3, "the context state");
    assert_eq!(ctx.position(), [1.0, 2.0, 3.0]);

    let mut code = vec![Opcode::PushFlag2000.to_byte()];
    code.extend_from_slice(&push_imm(0));
    code.push(Opcode::Play.to_byte());
    let s = script(&["a"], &code);
    let outcome = ctx.run(&s, &mut ScriptEnv::default());
    assert_eq!(
        ctx.stack(),
        [0x2000],
        "PUSH_FLAG_2000 sees the creation bit"
    );
    let [Effect::PlaySound(voice)] = outcome.effects.as_slice() else {
        panic!("expected one PlaySound, got {:?}", outcome.effects);
    };
    assert_eq!(voice.flags, 0x8001_A001);
    assert_eq!(voice.semitones, 2.5, "the semitones are the creation float");
    assert_eq!(ctx.flags(), 0x8001_A001, "PLAY restores the restore copy");

    ctx.set_position([4.0, 5.0, 6.0]);
    assert_eq!(ctx.position(), [4.0, 5.0, 6.0]);
}

#[test]
fn set_loop_zero_is_skipped_when_creation_bit_31_is_set() {
    // SET_LOOP reads the restore copy's sign bit, which only creation
    // writes.
    let mut code = push_imm(0).to_vec();
    code.push(Opcode::SetLoop.to_byte());
    let s = script(&[], &code);
    let mut ctx = Context::create([0.0; 3], 0.0, 0x8000_0000);
    ctx.run(&s, &mut ScriptEnv::default());
    assert_eq!(ctx.flags() & 0x10, 0);

    let mut ctx = Context::create([0.0; 3], 0.0, 0);
    ctx.run(&s, &mut ScriptEnv::default());
    assert_eq!(ctx.flags() & 0x10, 0x10, "the control: bit 31 clear");
}

/// `PUSH hi; PUSH lo; RAND` — the shape every retail script uses.
fn rand(lo: i32, hi: i32) -> Vec<u8> {
    let mut code = push_imm(hi).to_vec();
    code.extend_from_slice(&push_imm(lo));
    code.push(Opcode::Rand.to_byte());
    code
}

#[test]
fn rand_draws_from_the_clients_generator_inclusive_of_hi() {
    // The default environment's generator is `ClientRandom` in its default
    // state, 1. Its first two draws are 48271 and 182605794 -- the golden
    // vector in `eden_compat::client_random`. A draw returns
    // `lo + x % (hi - lo + 1)`.
    let mut code = rand(0, 999);
    code.extend_from_slice(&rand(0, 999));
    let s = script(&[], &code);
    let (ctx, _) = run(&s);
    assert_eq!(ctx.stack(), [48_271 % 1000, 182_605_794 % 1000]);
}

#[test]
fn a_rand_span_wider_than_i32_max_is_drawn_not_clamped() {
    // The divisor is `hi - lo + 1` in u32, so a span of four billion is an
    // ordinary draw. 48271 % 4000000001 == 48271.
    let s = script(&[], &rand(-2_000_000_000, 2_000_000_000));
    let (ctx, _) = run(&s);
    assert_eq!(ctx.stack(), [-2_000_000_000 + 48_271]);

    // The full i32 range wraps the divisor to 0, where the client crashes.
    // Eden's documented deviation: the draw is taken modulo 2^32, i.e.
    // `lo + x`.
    let s = script(&[], &rand(i32::MIN, i32::MAX));
    let (ctx, _) = run(&s);
    assert_eq!(ctx.stack(), [i32::MIN + 48_271]);
}

/// The music globals.
const EVENT_ID: u32 = 0x4DD9_5B92;
const EVENT_PARAM: u32 = 0x9735_747C;
const MISSION: u32 = 0x9F04_60BA;

/// Runs raw byte-code on a fresh context against `env`; returns the stack.
fn run_with(env: &mut ScriptEnv, code: &[u8]) -> (Vec<i32>, RunOutcome) {
    let mut ctx = Context::new();
    let outcome = ctx.run(&script(&[], code), env);
    (ctx.stack().to_vec(), outcome)
}

fn env_with(globals: &[(u32, i32)]) -> ScriptEnv {
    let mut env = ScriptEnv::default();
    env.variables.extend(globals.iter().copied());
    env
}

#[test]
fn op_19_pushes_the_event_id_and_op_22_the_event_param() {
    // Non-zero values in both keys, so swapping the keys turns both assertions
    // red.
    let mut env = env_with(&[(EVENT_ID, 7), (EVENT_PARAM, 3)]);
    assert_eq!(run_with(&mut env, &[0x19]).0, [7], "0x19 reads eventid");
    assert_eq!(run_with(&mut env, &[0x22]).0, [3], "0x22 reads evtparm");
}

#[test]
fn op_20_sets_the_event_and_zeroes_its_param_within_the_run() {
    // `PUSH 5; 0x20; 0x19; 0x22` with evtparm 3 before.
    let mut env = env_with(&[(EVENT_PARAM, 3)]);
    let mut code = push_imm(5).to_vec();
    code.extend_from_slice(&[0x20, 0x19, 0x22]);
    let (stack, _) = run_with(&mut env, &code);
    assert_eq!(stack, [5, 0]);
    assert_eq!(env.variables.get(&EVENT_ID), Some(&5));
    assert_eq!(env.variables.get(&EVENT_PARAM), Some(&0));
}

#[test]
fn op_23_tests_a_bit_of_the_event_param() {
    // The exchange shows it is the PARAM.
    let mut code = push_imm(3).to_vec();
    code.push(0x23);
    let mut env = env_with(&[(EVENT_PARAM, 0b1000), (EVENT_ID, 0)]);
    assert_eq!(run_with(&mut env, &code).0, [0b1000]);
    let mut env = env_with(&[(EVENT_PARAM, 0), (EVENT_ID, 0b1000)]);
    assert_eq!(run_with(&mut env, &code).0, [0]);
}

#[test]
fn op_26_is_a_music_fade_clamped_unsigned_and_writes_no_global() {
    // Not a mission-id store.
    for (operand, ms) in [(4000, 3500), (-1, 3500), (100, 100)] {
        let mut env = env_with(&[(MISSION, 77)]);
        let mut code = push_imm(operand).to_vec();
        code.push(0x26);
        let (stack, outcome) = run_with(&mut env, &code);
        assert_eq!(outcome.effects, [Effect::MusicFade { ms }], "{operand}");
        assert_eq!(stack, []);
        assert_eq!(env.variables.get(&MISSION), Some(&77), "{operand}");
        assert_eq!(env.variables.len(), 1, "{operand}: no global write");
    }
}

#[test]
fn the_host_sets_the_mission_id_as_a_global_that_scripts_can_read_and_overwrite() {
    let mut env = ScriptEnv::default();
    env.set_mission_id(42);
    let read = load(MISSION.cast_signed(), Opcode::GetGlobalVar);
    assert_eq!(run_with(&mut env, &read).0, [42]);
    // SET_GLOBAL_VAR can overwrite it: it is an ordinary entry.
    run_with(
        &mut env,
        &store(5, MISSION.cast_signed(), Opcode::SetGlobalVar),
    );
    assert_eq!(run_with(&mut env, &read).0, [5]);
}

#[test]
fn set_global_var_and_op_19_share_the_event_key() {
    let mut env = ScriptEnv::default();
    let mut code = store(9, EVENT_ID.cast_signed(), Opcode::SetGlobalVar);
    code.push(0x19);
    assert_eq!(run_with(&mut env, &code).0, [9]);
}

/// `(pops, pushes)` per opcode: `STORE_VAR`
/// is a peek-store (0, 0); `DROP` is `sp -= 1` (1, 0); the binary operators pop
/// `b` and overwrite `S[sp-1]` (2, 1); `ENV_*` pop a value and a time (2, 0);
/// `PLAY_MUSIC` pops a name and three tokens (4, 0); `RAND_NO_REPEAT` pops `a`,
/// `b`, `last` and pushes (3, 1); `SCALE_TYPE_VOLUME` pops three (3, 0);
/// `EAX_OCCLUSION` two (2, 0); `TEST_EVENT_PARAM_BIT` pops `b` and pushes (1,
/// 1).
const STACK_EFFECTS: [(usize, usize); 48] = [
    (0, 1), // 0x00 PUSH_VAR
    (0, 0), // 0x01 STORE_VAR (peek)
    (0, 1), // 0x02 PUSH_IMM
    (1, 0), // 0x03 DROP
    (2, 1), // 0x04 ADD
    (2, 1), // 0x05 SUB
    (2, 1), // 0x06 LT
    (1, 0), // 0x07 JZ
    (1, 0), // 0x08 JNZ
    (0, 0), // 0x09 JMP
    (0, 0), // 0x0a END
    (1, 0), // 0x0b WAIT
    (2, 1), // 0x0c RAND
    (1, 0), // 0x0d PLAY
    (1, 0), // 0x0e SET_PAN_PCT
    (1, 0), // 0x0f SET_VOLUME_PCT
    (1, 0), // 0x10 SET_PITCH_PCT
    (1, 0), // 0x11 SET_MODE
    (1, 0), // 0x12 DROP2
    (1, 0), // 0x13 SET_LOOP
    (2, 0), // 0x14 ENV_VOLUME
    (2, 0), // 0x15 ENV_PAN
    (2, 0), // 0x16 ENV_PITCH
    (1, 0), // 0x17 SET_VOLUME
    (1, 0), // 0x18 SET_CATEGORY
    (0, 1), // 0x19 PUSH_EVENT_ID
    (4, 0), // 0x1a PLAY_MUSIC
    (0, 0), // 0x1b WAIT_PLAYBACK
    (2, 1), // 0x1c EQ
    (1, 0), // 0x1d SET_EAX_PRESET
    (0, 1), // 0x1e PUSH_MUSIC_PLAYING
    (0, 0), // 0x1f MUSIC_STOP
    (1, 0), // 0x20 SET_MUSIC_EVENT
    (0, 1), // 0x21 PUSH_FLAG_2000
    (0, 1), // 0x22 PUSH_EVENT_PARAM
    (1, 1), // 0x23 TEST_EVENT_PARAM_BIT
    (0, 0), // 0x24 SET_FLAG_10000
    (1, 0), // 0x25 TRIGGER_EVENT
    (1, 0), // 0x26 MUSIC_FADE
    (3, 1), // 0x27 RAND_NO_REPEAT
    (2, 1), // 0x28 NE
    (3, 0), // 0x29 SCALE_TYPE_VOLUME
    (2, 0), // 0x2a EAX_OCCLUSION
    (1, 0), // 0x2b SET_RADIUS
    (2, 0), // 0x2c SET_KEYVAL
    (1, 1), // 0x2d GET_KEYVAL
    (2, 0), // 0x2e SET_GLOBAL_VAR
    (1, 1), // 0x2f GET_GLOBAL_VAR
];

#[test]
fn every_opcode_has_its_stack_effect_from_depth_8() {
    // Depth 8 is above every opcode's pop count, so no row underflows.
    // 50 is in range for every percentage and for WAIT. A stack-shape
    // instrument only: it cannot see a value.
    const DEPTH: usize = 8;
    for (byte, &(pops, pushes)) in (0u8..).zip(STACK_EFFECTS.iter()) {
        let mut code = Vec::new();
        for _ in 0..DEPTH {
            code.extend_from_slice(&push_imm(50));
        }
        let at = u16::try_from(code.len()).expect("small");
        code.push(byte);
        match Opcode::from_byte(byte).map(Opcode::operand_width) {
            // Register 0; a jump to the next instruction (the END).
            Some(1) => code.push(0),
            Some(2) => code.extend_from_slice(&(at + 3).to_le_bytes()),
            Some(4) => code.extend_from_slice(&50u32.to_le_bytes()),
            _ => {}
        }
        let s = script(&["a"], &code);
        let mut ctx = Context::new();
        ctx.run(&s, &mut ScriptEnv::default());
        assert_eq!(
            ctx.stack().len(),
            DEPTH - pops + pushes,
            "opcode {byte:#04x}: the opcode table says pops {pops}, pushes {pushes}"
        );
    }
}

// Property tests: the module-doc bounds ("How execution is bounded")
// checked against structured-random byte-code rather than hand-picked
// cases. `quickcheck` shrinks a failing case to a minimal counterexample.
//
// The programs are **opcode-shaped** (`assemble`), not raw bytes: 208 of
// 256 byte values are not opcodes, so raw input mostly faults on its first
// byte. `opcode_shaped_programs_execute_past_their_first_instruction`
// checks that the generator still does its job.
mod properties {
    use super::{
        ClientRandom, Context, Effect, INSTRUCTION_BUDGET, MAX_EFFECTS_PER_INSTRUCTION,
        STACK_CAPACITY, ScriptEnv, StopReason,
    };
    use crate::sound::script::{MAX_OPCODE, Opcode, SoundScript};

    /// `op % 48` is always an opcode, so this cannot fail.
    fn opcode(op: u8) -> Opcode {
        Opcode::from_byte(op % (MAX_OPCODE + 1)).expect("every byte below 48 is an opcode")
    }

    /// Opcode-shaped byte-code. Each `(op, operand)` pair becomes one
    /// instruction: opcode `op % 48`, then an operand of exactly the
    /// width the length table gives it, so a linear walk never meets an
    /// unknown opcode. A jump target is reduced modulo the assembled
    /// length plus one, so it lands anywhere in the code -- mid-instruction
    /// included -- or on the appended `END`.
    fn assemble(ops: &[(u8, u32)]) -> Vec<u8> {
        let len: usize = ops
            .iter()
            .map(|&(op, _)| usize::from(opcode(op).encoded_len()))
            .sum();
        let targets = u32::try_from(len).unwrap_or(u32::MAX).saturating_add(1);
        let mut code = Vec::with_capacity(len);
        for &(op, operand) in ops {
            let opcode = opcode(op);
            code.push(opcode.to_byte());
            match opcode.operand_width() {
                1 => code.push(operand.to_le_bytes()[0]),
                2 => {
                    let target = operand.checked_rem(targets).unwrap_or(0);
                    let target = u16::try_from(target).unwrap_or(u16::MAX);
                    code.extend_from_slice(&target.to_le_bytes());
                }
                4 => code.extend_from_slice(&operand.to_le_bytes()),
                _ => {}
            }
        }
        code
    }

    fn max_effects_per_run() -> usize {
        usize::try_from(INSTRUCTION_BUDGET * MAX_EFFECTS_PER_INSTRUCTION).unwrap_or(usize::MAX)
    }

    /// The quickcheck counterexample `([(224, 0), (55, 0)], 0)`, pinned.
    /// `224 % 48` is `SET_MUSIC_EVENT` and `55 % 48` is `JZ 0`: on an empty
    /// stack both pops read 0, so the jump is taken and the pair loops until
    /// the budget. Each `SET_MUSIC_EVENT` emits two effects, so 250 of them
    /// emit 500.
    #[test]
    fn set_music_event_in_a_loop_emits_two_effects_per_instruction() {
        let script = SoundScript::from_chunks(&[], &assemble(&[(224, 0), (55, 0)]));
        let mut ctx = Context::new();
        let mut env = ScriptEnv {
            rng: ClientRandom::new(0),
            ..ScriptEnv::default()
        };
        let outcome = ctx.run(&script, &mut env);
        assert_eq!(outcome.stop, StopReason::BudgetExhausted);
        assert_eq!(outcome.executed, INSTRUCTION_BUDGET);
        assert_eq!(ctx.stack(), []);
        assert_eq!(outcome.effects.len(), 500);
        assert!(outcome.effects.len() <= max_effects_per_run());
        assert!(outcome.effects.iter().all(|e| matches!(
            e,
            Effect::SetArtistryData {
                slot: 0 | 1,
                value: 0
            }
        )));
    }

    #[test]
    fn opcode_shaped_programs_execute_past_their_first_instruction() {
        // Deterministic input, from `ClientRandom`. Small operands, so that pushes
        // are plausible indices, delays and percentages rather than mostly out
        // of range.
        const PROGRAMS: u32 = 1_000;
        let mut rng = ClientRandom::new(1);
        let mut reached: u32 = 0;
        for _ in 0..PROGRAMS {
            let ops: Vec<(u8, u32)> = (0..16)
                .map(|_| (rng.next_u32().to_le_bytes()[0], rng.next_u32() % 64))
                .collect();
            let script = SoundScript::from_chunks(&[], &assemble(&ops));
            let outcome = Context::new().run(&script, &mut ScriptEnv::default());
            if outcome.executed >= 2 {
                reached += 1;
            }
        }
        assert!(
            reached * 2 > PROGRAMS,
            "only {reached} of {PROGRAMS} programs completed two instructions"
        );
    }

    quickcheck::quickcheck! {
        /// No program makes a run panic, and none makes it exceed the
        /// instruction budget -- which is the only thing standing between
        /// a backward jump and non-termination.
        fn qc_arbitrary_bytecode_terminates_within_the_budget(ops: Vec<(u8, u32)>, seed: u32) -> bool {
            let script = SoundScript::from_chunks(&[], &assemble(&ops));
            let mut ctx = Context::new();
            let mut env = ScriptEnv { rng: ClientRandom::new(seed), ..ScriptEnv::default() };
            let outcome = ctx.run(&script, &mut env);
            outcome.executed <= INSTRUCTION_BUDGET
                && ctx.stack().len() <= STACK_CAPACITY
                && outcome.effects.len() <= max_effects_per_run()
        }

        /// Re-entering a script that yields stays bounded run after run:
        /// the budget is per call, so a hostile script cannot make one
        /// caller loop forever, and the state it leaves behind cannot
        /// grow past the fixed stack.
        fn qc_repeated_runs_stay_bounded(ops: Vec<(u8, u32)>, pool: Vec<u8>, seed: u32) -> bool {
            let script = SoundScript::from_chunks(&pool, &assemble(&ops));
            let mut ctx = Context::new();
            let mut env = ScriptEnv { rng: ClientRandom::new(seed), ..ScriptEnv::default() };
            for _ in 0..8 {
                let outcome = ctx.run(&script, &mut env);
                if outcome.executed > INSTRUCTION_BUDGET || ctx.stack().len() > STACK_CAPACITY {
                    return false;
                }
                if outcome.stop == StopReason::BlockedOnPlayback {
                    ctx.set_live_voices(0);
                    ctx.set_music_playing(false);
                }
            }
            true
        }

        /// A stop that is not a yield leaves the context halted, and a
        /// halted context does nothing at all on re-entry. Without this
        /// a fault would be a silent no-op rather than a stop.
        fn qc_a_non_yielding_stop_halts_and_stays_halted(ops: Vec<(u8, u32)>) -> bool {
            let script = SoundScript::from_chunks(&[], &assemble(&ops));
            let mut ctx = Context::new();
            let mut env = ScriptEnv::default();
            let first = ctx.run(&script, &mut env);
            match first.stop {
                StopReason::Wait | StopReason::BlockedOnPlayback | StopReason::Ended => true,
                StopReason::Halted | StopReason::BudgetExhausted | StopReason::Fault(_) => {
                    if !ctx.is_halted() {
                        return false;
                    }
                    let again = ctx.run(&script, &mut env);
                    again.executed == 0
                        && again.stop == StopReason::Halted
                        && again.effects.is_empty()
                }
            }
        }

        /// An arbitrary constant pool never panics and never yields more
        /// entries than it has `wchar_t`s.
        fn qc_an_arbitrary_constant_pool_is_bounded_by_its_input(pool: Vec<u8>) -> bool {
            #[allow(
                clippy::integer_division,
                reason = "floor division is exactly the bound: N whole u16 units fit in pool.len() bytes"
            )]
            let bound = (pool.len() / 2).saturating_add(1);
            let script = SoundScript::from_chunks(&pool, &[]);
            script.strings().len() <= bound
        }
    }
}

/// Every opcode must execute without panicking from an empty context, on
/// its own. This is the cheap version of the fuzz target: it proves no
/// opcode has a path that indexes or allocates before it checks.
#[test]
fn every_opcode_runs_from_an_empty_stack_without_panicking() {
    for byte in 0..=super::super::script::MAX_OPCODE {
        let code = [byte, byte, byte];
        let s = script(&["a", "b"], &code);
        let mut ctx = Context::new();
        let mut env = ScriptEnv::default();
        // The guard is that this returns.
        ctx.run(&s, &mut env);
    }
}
