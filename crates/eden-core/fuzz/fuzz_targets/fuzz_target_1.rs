#![no_main]

use eden_core::Cursor;
use libfuzzer_sys::fuzz_target;

// Drives Cursor through a mixed sequence of reads derived from the fuzz input
// itself, so libFuzzer can explore both the data and the "which op next"
// decisions.
fuzz_target!(|data: &[u8]| {
    let mut c = Cursor::new(data);
    let mut guard = 0;
    while !c.is_empty() && guard < 4096 {
        guard += 1;
        let Ok(selector) = c.u8() else { break };
        let _ = match selector % 9 {
            0 => c.u8().map(|_| ()),
            1 => c.u16_le().map(|_| ()),
            2 => c.u32_le().map(|_| ()),
            3 => c.u64_le().map(|_| ()),
            4 => c.f32_le().map(|_| ()),
            5 => c.skip(usize::from(selector)).map(|_| ()),
            6 => c.take(usize::from(selector)).map(|_| ()),
            7 => c.tag(b"TEST").map(|_| ()),
            _ => c
                .bounded_count(usize::from(selector), usize::from(selector).max(1))
                .map(|_| ()),
        };
    }
});
