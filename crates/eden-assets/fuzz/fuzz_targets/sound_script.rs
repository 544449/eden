#![no_main]

use eden_assets::sound::script::ScriptListing;
use eden_assets::sound::vm::{
    Context, EVENT_ID_KEY, EVENT_PARAM_KEY, INSTRUCTION_BUDGET, MAX_EFFECTS_PER_INSTRUCTION,
    ScriptEnv, ScriptRng, StopReason,
};
use eden_assets::sound::{Opcode, SoundScript};
use libfuzzer_sys::fuzz_target;

// The sound-script decoder and its interpreter, behind a selector byte.
//
// Two surfaces, and the second is the interesting one. The decoder is an
// ordinary payload parser over the archive bytes: two chunks out of an `ffna`
// container, a `wchar_t` constant pool split on NUL, and a byte-code stream
// whose instruction lengths come from a 48-entry table. The **VM** is the part
// no other fuzz target in this crate covers — it is the only place in Eden
// where file bytes drive a program counter. A jump target is an absolute `u16`
// straight out of the file and may land mid-instruction or past the end; the
// operand stack underflows on ordinary retail-shaped input, by design
// (which requires that underflow be survivable and
// not a panic); and the only loop construct the language has is a backward
// jump, so nothing but the instruction budget stands between a hostile script
// and non-termination.
//
// So the properties asserted here are the bounds themselves: the run
// terminates, it executes no more than the budget, the operand stack never
// exceeds its fixed capacity, and a halted context stays halted. Anything the
// interpreter *asks for* is data and cannot escape — no effect this target
// produces can reach an audio device, because Eden has none.
fuzz_target!(|data: &[u8]| {
    let Some((&selector, rest)) = data.split_first() else {
        return;
    };

    if selector & 1 == 0 {
        // The whole container path, exactly as the script load reads it.
        let Ok(script) = SoundScript::from_container(rest) else {
            return;
        };
        walk(&script);
        interpret(&script, selector);
    } else {
        // The two chunks split directly, so the fuzzer is not spending its
        // budget rediscovering the `ffna` framing another target already
        // covers. A leading `u16` says how much of the input is the pool.
        let Some((split, payload)) = rest.split_at_checked(2) else {
            return;
        };
        let at = usize::from(u16::from_le_bytes([split[0], split[1]])).min(payload.len());
        let (pool, code) = payload.split_at(at);
        let script = SoundScript::from_chunks(pool, code);
        walk(&script);
        interpret(&script, selector);
    }
});

/// The decoder's own invariants over a linear walk.
fn walk(script: &SoundScript) {
    // The loader appends its own terminator, so a script is never empty and
    // the byte-code is exactly one byte longer than the chunk it came from.
    assert!(!script.code().is_empty());
    assert_eq!(
        script.code().last().copied(),
        Some(Opcode::End.to_byte()),
        "the loader's appended END must be the last byte"
    );

    let code_len = u32::try_from(script.code().len()).unwrap_or(u32::MAX);
    let mut previous_end = 0_u32;
    let mut seen = 0_usize;
    for step in ScriptListing::new(script.code()) {
        let Ok(instruction) = step else {
            // An error ends the iterator; nothing may follow it.
            seen += 1;
            break;
        };
        seen += 1;
        assert_eq!(
            instruction.offset, previous_end,
            "a linear walk must be contiguous"
        );
        let end = instruction.next_offset();
        assert!(
            end > instruction.offset && end <= code_len,
            "instruction at {} runs to {end} of {code_len}",
            instruction.offset
        );
        assert_eq!(
            u32::from(instruction.opcode.encoded_len()),
            end - instruction.offset
        );
        // The script format's machine-checkable invariant, on every real
        // instruction the fuzzer reaches.
        assert_eq!(
            instruction.opcode.encoded_len(),
            1 + instruction.opcode.operand_width()
        );
        previous_end = end;
    }
    // A walk of an n-byte buffer yields at most n items, since every
    // instruction is at least one byte.
    assert!(seen <= script.code().len());

    // Every constant-pool index either resolves or does not; neither may
    // panic, and the negative indices only the VM can produce are included.
    for index in [-1_i32, 0, 1, i32::MAX, i32::MIN] {
        let _ = script.string(index);
    }
}

/// The interpreter's bounds. Several runs, because the budget is *per run*
/// and a script that yields can be re-entered indefinitely.
fn interpret(script: &SoundScript, selector: u8) {
    let mut ctx = Context::new();
    let mut env = ScriptEnv {
        rng: ScriptRng::new(u32::from(selector)),
        ..ScriptEnv::default()
    };
    // The event id and its parameter are entries of the global table, not
    // fields. `0x19` reads the id; `0x22`/`0x23` read the parameter.
    env.variables.insert(EVENT_ID_KEY, i32::from(selector));
    env.variables.insert(EVENT_PARAM_KEY, i32::from(selector));

    for _ in 0..8 {
        let before_halted = ctx.is_halted();
        let outcome = ctx.run(script, &mut env);

        assert!(
            outcome.executed <= INSTRUCTION_BUDGET,
            "the instruction budget is what makes a backward jump terminate"
        );
        assert!(
            ctx.stack().len() <= eden_assets::sound::STACK_CAPACITY,
            "the operand stack is fixed and cannot grow"
        );
        // At most two effects per instruction (`SET_MUSIC_EVENT`), so the
        // effect list is bounded by the budget rather than by the file.
        assert!(
            u32::try_from(outcome.effects.len()).unwrap_or(u32::MAX)
                <= INSTRUCTION_BUDGET * MAX_EFFECTS_PER_INSTRUCTION
        );

        if before_halted {
            assert_eq!(outcome.stop, StopReason::Halted);
            assert_eq!(outcome.executed, 0, "a halted context does nothing");
            assert!(outcome.effects.is_empty());
        }

        // A stop that is not a yield leaves nothing to resume into.
        match outcome.stop {
            StopReason::Wait | StopReason::BlockedOnPlayback => {}
            StopReason::Halted | StopReason::BudgetExhausted | StopReason::Fault(_) => {
                assert!(ctx.is_halted());
            }
            StopReason::Ended => {}
        }

        // WAIT_PLAYBACK only blocks while playback is live; report it finished
        // so the next iteration makes progress rather than spinning on the
        // same instruction.
        if outcome.stop == StopReason::BlockedOnPlayback {
            ctx.set_live_voices(0);
            ctx.set_music_playing(false);
        }
    }
}
