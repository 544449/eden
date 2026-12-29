#![no_main]

use eden_network::game::connect::GameConnectHeader;
use eden_network::game::{Event, GameMessage, GameSession, GameSessionConfig, RECV_TABLE};
use libfuzzer_sys::fuzz_target;

// The whole receive path of the game link, behind the key frame: reassembly,
// the 482-row table walker, the load sequencer and the typed layer.
//
// The first input byte picks a registered opcode to start the stream with,
// so every row's walker gets budget without the fuzzer guessing a 16-bit
// opcode; the second picks the segment size. Properties: never a panic; a
// decode error stops the session and nothing after it is accepted; the typed
// layer never fails a message the walker accepted.
fuzz_target!(|data: &[u8]| {
    let [pick, seg, body @ ..] = data else {
        return;
    };
    let registered: Vec<u16> = RECV_TABLE
        .iter()
        .filter(|f| f.is_registered())
        .map(|f| f.opcode)
        .collect();
    let opcode = registered[usize::from(*pick) % registered.len()];

    let header = GameConnectHeader {
        build_id: eden_network::game::build::BUILD_38833,
        world_id: 0,
        map_id: 0,
        player_hash: 0,
        account_uuid: [0; 16],
        character_uuid: [0; 16],
        unknown0: 0,
        unknown1: 0,
    };
    let mut session =
        GameSession::new(GameSessionConfig::new(header, vec![0; 64])).expect("a known build");
    session.handle(Event::Connected).expect("connect");
    let mut key = vec![0x00, 0x16];
    key.extend_from_slice(&[0; 20]);
    session.handle(Event::Received(&key)).expect("key frame");

    let mut stream = opcode.to_le_bytes().to_vec();
    stream.extend_from_slice(body);
    let segment = usize::from(*seg).max(1);
    let mut stopped = false;
    for chunk in stream.chunks(segment) {
        let result = session.handle_observed(Event::Received(chunk), &mut |message| {
            GameMessage::from_message(message)
                .expect("the typed layer accepts every walked message");
        });
        if stopped {
            assert!(result.is_err(), "nothing is accepted after a fatal error");
        }
        if result.is_err() {
            stopped = true;
        }
    }
});
