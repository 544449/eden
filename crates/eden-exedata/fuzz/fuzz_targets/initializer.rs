#![no_main]

use eden_exedata::idiom::initializer::{self, MAX_STEPS};
use eden_exedata::pe::PeImage;
use libfuzzer_sys::fuzz_target;

// The startup-table runner (`idiom::initializer`). A target on the card-frame reader alone would
// almost never get past its search, so the runner gets a target of its own. Seeds:
// `fuzz/src/bin/seed.rs`, all Eden-made bytes.
//
// Input: byte 0 picks the mode.
//
//   0  `run` over raw code. Byte 1 is where the code ends (as a share of the
//      rest); the tail after it serves the loads: address `a` reads the 4
//      bytes at offset `a` of the tail.
//   1  `writes_to` over a parsed PE. Bytes 1..5 are the target address, the
//      rest is the image; the code is every section's bytes in turn.
//
// Hunted: a panic, a run that returns more stores than it had steps, and a
// hang (every step moves forward, so a run is at most MAX_STEPS long).

fuzz_target!(|data: &[u8]| {
    let Some((&mode, rest)) = data.split_first() else {
        return;
    };
    match mode {
        0 => {
            let Some((&cut, rest)) = rest.split_first() else {
                return;
            };
            let at = rest.len() * usize::from(cut) / 255;
            let (code, pool) = rest.split_at(at);
            let read = |a: u32| {
                let a = usize::try_from(a).ok()?;
                pool.get(a..a.checked_add(4)?)?.first_chunk::<4>().copied()
            };
            if let Ok(writes) = initializer::run(code, 0, &read) {
                assert!(writes.len() <= MAX_STEPS, "more stores than steps");
            }
            let _ = initializer::find(code, 0x0040_1000);
        }
        1 => {
            let Some((va, image)) = rest.split_first_chunk::<4>() else {
                return;
            };
            let Ok(image) = PeImage::parse(image) else {
                return;
            };
            let va = u32::from_le_bytes(*va);
            // Bounded: thousands of headers over one large raw range would
            // cost sections × size and read as a false timeout.
            for section in image.sections().take(16) {
                let start = image.image_base() + u64::from(section.virtual_address);
                let len = section.raw_size.min(section.virtual_size);
                let Ok(code) = image.read_va(start, len) else {
                    continue;
                };
                if let Ok(writes) = initializer::writes_to(&image, code, va) {
                    assert!(writes.len() <= MAX_STEPS, "more stores than steps");
                }
            }
            if let Some(b) = initializer::const_bytes(&image, va, 4) {
                assert_eq!(b.len(), 4);
            }
        }
        _ => {}
    }
});
