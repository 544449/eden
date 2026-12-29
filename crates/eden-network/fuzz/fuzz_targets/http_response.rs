#![no_main]

use eden_network::http::NetworkError;
use eden_network::http::response::{Complete, ResponseReader};
use libfuzzer_sys::fuzz_target;

// The Eden-owned HTTP/1.1 response parser (`http::response`), which Eden
// put between the portal and a server Eden does not control.
//
// The first input byte chooses the read size (1..=64) and the cap (64 KiB, or
// 4 bytes so the cap paths are reachable); the rest is the byte stream. It is
// read twice, whole and in pieces. Properties: never a panic; the refusal is
// `Io` or `BodyTooLarge` at this cap and nothing else; a completed response is
// never `1xx` and never over the cap; and the split does not change the
// status, the body or the refusal. A split may make a connection reusable
// only by leaving extra bytes unread.
//
// The same property runs on stable, over the seeds and 20,000 deterministic
// mutations: `http::response::tests::a_deterministic_mutation_sweep_*`.
/// Seed bits 0-5: the read size, minus one.
const STEP_MASK: u8 = 0x3F;
/// Seed bit 6: the small cap.
const SMALL_CAP_BIT: u8 = 0x40;
/// The portal's cap (`eden-portal`'s `MAX_RESPONSE_BYTES`).
const PORTAL_CAP: usize = 64 * 1024;
/// A cap small enough for every cap path to be reachable.
const SMALL_CAP: usize = 4;
/// The first status that is not interim (`1xx`).
const FIRST_FINAL_STATUS: u16 = 200;

fuzz_target!(|data: &[u8]| {
    let Some((&seed, stream)) = data.split_first() else {
        return;
    };
    let step = usize::from(seed & STEP_MASK) + 1;
    let cap = if seed & SMALL_CAP_BIT == 0 {
        PORTAL_CAP
    } else {
        SMALL_CAP
    };

    let whole = read(stream, cap, stream.len().max(1));
    let split = read(stream, cap, step);
    match (&whole, &split) {
        (Ok(w), Ok(s)) => {
            assert_eq!(w.response, s.response, "the split changed the response");
            assert!(!w.reusable || s.reusable, "the split lost reusability");
        }
        (Err(w), Err(s)) => assert_eq!(w, s, "the split changed the refusal"),
        _ => panic!("the split changed whether the response parsed"),
    }
    match whole {
        Ok(done) => {
            assert!(
                done.response.status >= FIRST_FINAL_STATUS,
                "a 1xx reached the caller"
            );
            assert!(done.response.body.len() <= cap, "a body over the cap");
        }
        Err(NetworkError::Io) => {}
        Err(NetworkError::BodyTooLarge { limit }) => assert_eq!(limit, cap),
        Err(other) => panic!("the reader produced {other:?}"),
    }
});

fn read(stream: &[u8], cap: usize, step: usize) -> Result<Complete, NetworkError> {
    let mut reader = ResponseReader::new(cap);
    for piece in stream.chunks(step) {
        if let Some(done) = reader.push(piece)? {
            return Ok(done);
        }
    }
    reader.finish()
}
