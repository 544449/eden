#![no_main]

use eden_network::file::FileSession;
use libfuzzer_sys::fuzz_target;

// Fuzzes the 4-byte-header framing loop, fed arbitrary byte streams with segment boundaries inside
// headers.
//
// The session is driven to `Ready` first, because the interesting surface is
// behind the handshake: file-info sizes, payload accounting, the batch epoch
// and the reassembly arena. A fuzzer would otherwise spend its whole budget
// failing to synthesise a 0x20-byte `BuildFileIds` message.
//
// The first input byte chooses the segment size, so the corpus covers
// one-byte-at-a-time delivery — a boundary inside every header — as well as
// whole-message and multi-message segments.
fuzz_target!(|data: &[u8]| {
    let Some((&seed, body)) = data.split_first() else {
        return;
    };

    let mut session = FileSession::new();
    session.on_connected();
    // Ids the fuzzer can legitimately be answered about; without them every
    // file-info message is rejected as unsolicited and the transfer path is
    // unreachable.
    session.request_files(&[0, 1, 2, 0xFFFF_FFFF]);

    // A minimal `BuildFileIds` (type 2, 0x20 bytes) in the initial epoch.
    let mut handshake = vec![0xF1, 0x02, 0x20, 0x00];
    handshake.extend_from_slice(&[0u8; 0x1c]);
    if session.on_data(&handshake).is_err() {
        return;
    }
    while session.next_action().is_some() {}

    let step = usize::from(seed).max(1);
    for chunk in body.chunks(step) {
        if session.on_data(chunk).is_err() {
            break;
        }
        while session.next_action().is_some() {}
    }
});
