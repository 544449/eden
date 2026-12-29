#![no_main]

use eden_network::game::StreamDecoder;
use eden_network::game::creation::{self, CreationMessage};
use libfuzzer_sys::fuzz_target;

// The character-creation `StoC` decoders: 392 CreationComplete, 393/394 the
// creation-data brackets, 395 CreationError.
//
// The first input byte picks the opcode, so every decoder gets the whole
// budget rather than waiting for the fuzzer to guess a 16-bit opcode; the
// rest is the body, fed through the real reassembly path. Properties: never a
// panic, and a completion never carries a summary past the client's 64-byte
// bound or a name past 19 units.
fuzz_target!(|data: &[u8]| {
    let Some((&pick, body)) = data.split_first() else {
        return;
    };
    let opcodes = creation::creation_opcodes();
    let (opcode, _) = opcodes[usize::from(pick) % opcodes.len()];
    let mut decoder = StreamDecoder::new();
    decoder.push(&opcode.to_le_bytes());
    decoder.push(body);

    while let Some(Ok(message)) = decoder.next_message() {
        if let Ok(Some(CreationMessage::Complete(created))) =
            CreationMessage::from_message(&message)
        {
            assert!(created.summary_on_wire().len() <= creation::CHARACTER_SUMMARY_MAX);
            assert!(created.name_units_on_wire().len() <= creation::NAME_MAX_UNITS);
        }
    }
});
