#![no_main]

use eden_text::fixup::fixup;
use eden_text::{Origin, Resolved, Run};
use libfuzzer_sys::fuzz_target;

// The fixup engine (`eden_text::fixup`) over
// arbitrary resolved text. The first byte picks the language and the default
// gender; the rest is little-endian UTF-16, split into two runs at a point
// the second byte picks, so the run partition is exercised. Hunted:
//
//   1. A panic of any kind.
//   2. Output longer than the input (the module docs' allocation bound).
//   3. A broken partition: an empty run, or two adjacent runs of one origin.
fuzz_target!(|data: &[u8]| {
    let Some((&head, rest)) = data.split_first() else {
        return;
    };
    let Some((&cut, rest)) = rest.split_first() else {
        return;
    };
    let units: Vec<u16> = rest
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect();
    let at = usize::from(cut).min(units.len());
    let (a, b) = units.split_at(at);
    let mut runs = Vec::new();
    if !a.is_empty() {
        runs.push(Run {
            origin: Origin::Template,
            text: a.to_vec(),
        });
    }
    if !b.is_empty() {
        runs.push(Run {
            origin: Origin::Coded,
            text: b.to_vec(),
        });
    }
    let input = Resolved { runs };
    let language = u32::from(head & 0x1F);
    let feminine = head & 0x80 != 0;
    let Ok(out) = fixup(&input, language, feminine) else {
        return;
    };
    assert!(out.len() <= input.len(), "output grew");
    assert!(out.runs.iter().all(|r| !r.text.is_empty()), "empty run");
    assert!(
        out.runs.windows(2).all(|w| w[0].origin != w[1].origin),
        "runs not maximal"
    );
});
