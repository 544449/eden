#![no_main]

use eden_assets::texmod::pack::{parse_def, parse_hash};
use libfuzzer_sys::fuzz_target;

// `texmod.def` and the hash pattern over arbitrary bytes.
//
// Properties beyond "never panics":
//
//   1. every line kept has a non-zero hash and a non-empty name with no
//      line break in it;
//   2. no more lines are kept than the input has;
//   3. `parse_hash` of a hash written as `0x{:016X}` reads it back.
fuzz_target!(|data: &[u8]| {
    let lines = parse_def(data);
    assert!(lines.len() <= data.split(|&b| b == b'\n').count());
    for line in &lines {
        assert_ne!(line.hash, 0);
        assert!(!line.name.is_empty());
        assert!(!line.name.contains(&b'\n') && !line.name.contains(&b'\r'));
    }
    if let Some(h) = parse_hash(data) {
        let text = format!("0x{h:016X}");
        assert_eq!(parse_hash(text.as_bytes()), Some(h));
    }
});
